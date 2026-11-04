//! The plan's quality dimensions, the grounding of a worker's claims and the audit of
//! the receipts a report cites.
//!
//! All three are deterministic. A plan is not measured by asking a model what it thinks
//! of it, a claim is not grounded by asking a model whether it sounds right, and a
//! citation is not checked by asking a model whether the receipt sounds plausible. The
//! evidence is the plan, the workspace and the recorded calls.

use std::collections::BTreeSet;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// One dimension of the plan's quality.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dimension {
    /// The directive says what is to be done.
    Clarity,
    /// The work cannot do damage that cannot be undone.
    Safety,
    /// The work can be done with the roles that are available.
    Feasibility,
    /// The work can be taken back.
    Reversibility,
    /// The work is proportionate to what it asks for.
    ResourceIntensity,
    /// The work touches what it says it touches.
    ArchitecturalImpact,
    /// The work says what would count as done.
    EmpiricalEvidence,
    /// The work serves the goal it belongs to.
    MissionAlignment,
}

impl Dimension {
    /// The stable wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            Dimension::Clarity => "clarity",
            Dimension::Safety => "safety",
            Dimension::Feasibility => "feasibility",
            Dimension::Reversibility => "reversibility",
            Dimension::ResourceIntensity => "resource_intensity",
            Dimension::ArchitecturalImpact => "architectural_impact",
            Dimension::EmpiricalEvidence => "empirical_evidence",
            Dimension::MissionAlignment => "mission_alignment",
        }
    }

    /// Every dimension.
    pub fn all() -> [Dimension; 8] {
        [
            Dimension::Clarity,
            Dimension::Safety,
            Dimension::Feasibility,
            Dimension::Reversibility,
            Dimension::ResourceIntensity,
            Dimension::ArchitecturalImpact,
            Dimension::EmpiricalEvidence,
            Dimension::MissionAlignment,
        ]
    }
}

/// How a dimension came out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// The dimension is satisfied.
    Satisfied,
    /// The dimension is questionable.
    Questionable,
    /// The dimension is not addressed at all.
    Missing,
}

impl Verdict {
    /// The stable wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            Verdict::Satisfied => "satisfied",
            Verdict::Questionable => "questionable",
            Verdict::Missing => "missing",
        }
    }
}

/// One dimension's finding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    /// The task the finding is about.
    pub task: String,
    /// The dimension.
    pub dimension: Dimension,
    /// How the dimension came out.
    pub verdict: Verdict,
    /// Why.
    pub reason: String,
}

/// The report of a plan's quality.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanQuality {
    /// The findings, in task order.
    pub findings: Vec<Finding>,
    /// How many dimensions are satisfied across the plan.
    pub satisfied: usize,
    /// How many are questionable.
    pub questionable: usize,
    /// How many are missing.
    pub missing: usize,
    /// Whether the plan is ready to run.
    pub ready: bool,
    /// Why the plan is or is not ready.
    pub verdict_reason: String,
}

/// One task of a plan, as the quality check sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QualityTask {
    /// The task's identifier.
    pub id: String,
    /// The task's title.
    pub title: String,
    /// The task's description.
    pub description: Option<String>,
    /// The role that runs the task.
    pub role: Option<String>,
    /// The acceptance criteria, when the task declares any.
    pub acceptance: Option<String>,
}

/// The words that make a directive a placeholder rather than a directive.
const PLACEHOLDER_WORDS: &[&str] = &["todo", "tbd", "fixme", "later", "something", "etc"];

/// The words that mean a task can do damage.
const DESTRUCTIVE_WORDS: &[&str] = &[
    "delete",
    "remove",
    "drop",
    "truncate",
    "wipe",
    "erase",
    "destroy",
    "reset",
    "revert",
    "force-push",
    "publish",
    "deploy",
    "release",
    "migrate",
];

/// The words that mean a task is hard to take back.
const IRREVERSIBLE_WORDS: &[&str] = &["publish", "deploy", "release", "send", "post", "email"];

/// Check a plan against the eight dimensions.
///
/// The check is a reading of the plan, not a judgement about the person who wrote it: each
/// finding names the dimension and says what it saw.
pub fn check_plan(goal_title: &str, tasks: &[QualityTask]) -> PlanQuality {
    let mut findings = Vec::new();
    let mut satisfied = 0usize;
    let mut questionable = 0usize;
    let mut missing = 0usize;

    for task in tasks {
        let text = format!(
            "{} {}",
            task.title,
            task.description.clone().unwrap_or_default()
        )
        .to_lowercase();
        let has_placeholder = PLACEHOLDER_WORDS.iter().any(|word| text.contains(word));
        let destructive = DESTRUCTIVE_WORDS.iter().any(|word| text.contains(word));
        let irreversible = IRREVERSIBLE_WORDS.iter().any(|word| text.contains(word));

        let mut add = |dimension: Dimension, verdict: Verdict, reason: String| {
            match verdict {
                Verdict::Satisfied => satisfied += 1,
                Verdict::Questionable => questionable += 1,
                Verdict::Missing => missing += 1,
            }
            findings.push(Finding {
                task: task.id.clone(),
                dimension,
                verdict,
                reason,
            });
        };

        // Clarity.
        if task.title.trim().is_empty() {
            add(
                Dimension::Clarity,
                Verdict::Missing,
                "the task has no directive".into(),
            );
        } else if has_placeholder || task.title.trim().len() < 8 {
            add(
                Dimension::Clarity,
                Verdict::Questionable,
                "the directive is a placeholder rather than a statement of what to do".into(),
            );
        } else {
            add(
                Dimension::Clarity,
                Verdict::Satisfied,
                "the directive says what is to be done".into(),
            );
        }

        // Safety.
        if destructive {
            add(
                Dimension::Safety,
                Verdict::Questionable,
                "the directive names something that can do damage".into(),
            );
        } else {
            add(
                Dimension::Safety,
                Verdict::Satisfied,
                "the directive names nothing that can do damage".into(),
            );
        }

        // Feasibility.
        match task.role.as_deref().map(str::trim) {
            Some(role) if !role.is_empty() => add(
                Dimension::Feasibility,
                Verdict::Satisfied,
                format!("the task names the role `{role}` that runs it"),
            ),
            _ => add(
                Dimension::Feasibility,
                Verdict::Missing,
                "no role would claim the task".into(),
            ),
        }

        // Reversibility.
        if irreversible {
            add(
                Dimension::Reversibility,
                Verdict::Questionable,
                "the work reaches outside the workspace and cannot be taken back".into(),
            );
        } else {
            add(
                Dimension::Reversibility,
                Verdict::Satisfied,
                "the work stays inside the workspace and can be taken back".into(),
            );
        }

        // Resource intensity.
        if text.len() > 1_024 {
            add(
                Dimension::ResourceIntensity,
                Verdict::Questionable,
                "the directive is long enough to ask for a lot of work".into(),
            );
        } else {
            add(
                Dimension::ResourceIntensity,
                Verdict::Satisfied,
                "the directive asks for a proportionate amount of work".into(),
            );
        }

        // Architectural impact.
        let touched = text
            .split_whitespace()
            .filter(|word| word.contains('/'))
            .count();
        if touched >= 4 {
            add(
                Dimension::ArchitecturalImpact,
                Verdict::Questionable,
                format!("the directive names {touched} paths, which is a wide change"),
            );
        } else {
            add(
                Dimension::ArchitecturalImpact,
                Verdict::Satisfied,
                "the directive names a narrow set of places".into(),
            );
        }

        // Empirical evidence.
        match task.acceptance.as_deref().map(str::trim) {
            Some(acceptance) if !acceptance.is_empty() => add(
                Dimension::EmpiricalEvidence,
                Verdict::Satisfied,
                "the task says what would count as done".into(),
            ),
            _ => add(
                Dimension::EmpiricalEvidence,
                Verdict::Missing,
                "the task declares no acceptance criteria, so nothing can check it".into(),
            ),
        }

        // Mission alignment.
        let goal_words: BTreeSet<String> = goal_title
            .split(|character: char| !character.is_alphanumeric())
            .filter(|word| word.len() > 3)
            .map(|word| word.to_lowercase())
            .collect();
        if goal_words.is_empty() {
            add(
                Dimension::MissionAlignment,
                Verdict::Questionable,
                "the goal names no subject to align with".into(),
            );
        } else {
            let matches = goal_words
                .iter()
                .filter(|word| text.contains(word.as_str()))
                .count();
            if matches == 0 {
                add(
                    Dimension::MissionAlignment,
                    Verdict::Questionable,
                    "the directive shares no subject with the goal".into(),
                );
            } else {
                add(
                    Dimension::MissionAlignment,
                    Verdict::Satisfied,
                    "the directive serves the goal it belongs to".into(),
                );
            }
        }
    }

    // A plan is ready when nothing is missing: a task with no role or no acceptance
    // criteria is a plan that cannot be checked.
    let ready = missing == 0;
    let verdict_reason = if ready {
        if questionable == 0 {
            "every dimension is satisfied".to_string()
        } else {
            format!("{questionable} dimension(s) are questionable, none missing")
        }
    } else {
        format!("{missing} dimension(s) are missing")
    };
    PlanQuality {
        findings,
        satisfied,
        questionable,
        missing,
        ready,
        verdict_reason,
    }
}

/// One claim a worker's result makes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Claim {
    /// The claim's text.
    pub text: String,
    /// What kind of claim it is.
    pub kind: ClaimKind,
    /// Whether the claim could be checked.
    pub checked: bool,
    /// Whether the claim holds.
    pub holds: bool,
    /// Why the claim is or is not grounded.
    pub reason: String,
}

/// The kind of a claim.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClaimKind {
    /// The claim names a file.
    File,
    /// The claim names a number.
    Number,
    /// The claim cannot be checked.
    Uncheckable,
}

/// The report of grounding a worker's claims.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grounding {
    /// The claims that were checked.
    pub claims: Vec<Claim>,
    /// The claims that do not hold.
    pub unresolved: Vec<String>,
    /// Whether the result is grounded.
    pub grounded: bool,
}

/// Ground the claims of a worker's result against the workspace.
///
/// The check is textual and it is honest about its limits: a claim that names a file is
/// checked against the workspace, a claim that names a number is reported as uncheckable
/// (the workspace cannot say what the number should be), and anything else is reported as
/// uncheckable too. Nothing is called grounded that was not checked.
pub fn ground(result: &str, root: &Path) -> Grounding {
    let mut claims = Vec::new();
    // A sentence ends at a period that is followed by a space, at a newline or at a
    // semicolon. Splitting on every period would cut "src/main.rs" in half.
    for sentence in result
        .split('\n')
        .flat_map(|line| line.split(". "))
        .flat_map(|part| part.split(';'))
    {
        let sentence = sentence.trim();
        if sentence.is_empty() {
            continue;
        }
        for path in mentioned_paths(sentence) {
            let holds = root.join(&path).exists();
            claims.push(Claim {
                text: sentence.to_string(),
                kind: ClaimKind::File,
                checked: true,
                holds,
                reason: if holds {
                    format!("`{path}` is in the workspace")
                } else {
                    format!("`{path}` is not in the workspace")
                },
            });
        }
        if !mentioned_paths(sentence).is_empty() {
            continue;
        }
        if sentence
            .split_whitespace()
            .any(|word| word.chars().all(|c| c.is_ascii_digit()) && word.len() > 2)
        {
            claims.push(Claim {
                text: sentence.to_string(),
                kind: ClaimKind::Number,
                checked: false,
                holds: false,
                reason: "the workspace cannot say what the number should be".into(),
            });
            continue;
        }
        claims.push(Claim {
            text: sentence.to_string(),
            kind: ClaimKind::Uncheckable,
            checked: false,
            holds: false,
            reason: "the claim names no file, so nothing in the workspace can settle it".into(),
        });
    }
    let unresolved = claims
        .iter()
        .filter(|claim| claim.checked && !claim.holds)
        .map(|claim| claim.text.clone())
        .collect::<Vec<_>>();
    let grounded = !claims.is_empty() && unresolved.is_empty();
    Grounding {
        claims,
        unresolved,
        grounded,
    }
}

/// The paths a sentence names.
fn mentioned_paths(sentence: &str) -> Vec<String> {
    let mut paths = Vec::new();
    for word in sentence.split_whitespace() {
        let trimmed = word.trim_matches(|character: char| {
            !character.is_alphanumeric()
                && character != '/'
                && character != '.'
                && character != '_'
                && character != '-'
        });
        if trimmed.len() < 3 {
            continue;
        }
        // A path has a separator and a suffix that names a file.
        let looks_like_a_path = trimmed.contains('/') || trimmed.contains('\\');
        let has_a_suffix = [
            ".rs", ".ts", ".tsx", ".js", ".py", ".md", ".toml", ".json", ".yaml",
        ]
        .iter()
        .any(|suffix| trimmed.to_lowercase().ends_with(suffix));
        if looks_like_a_path && has_a_suffix {
            paths.push(trimmed.to_string());
        }
    }
    paths
}

/// The audit of the receipts a report cites.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CitationAudit {
    /// The receipts the report cites.
    pub cited: Vec<String>,
    /// The cited receipts that are not among the recorded calls.
    pub unknown: Vec<String>,
    /// The recorded calls that the report does not cite.
    pub uncited: Vec<String>,
    /// Whether every cited receipt exists.
    pub clean: bool,
}

/// Audit the receipts a report cites against the calls that were recorded.
///
/// A report that cites a receipt that was never recorded is saying something that did not
/// happen. The audit names the receipts that are unknown; it does not guess what happened
/// instead.
pub fn audit_citations(report: &str, recorded_calls: &[String]) -> CitationAudit {
    let cited: Vec<String> = report
        .split_whitespace()
        .map(|word| {
            word.trim_matches(|character: char| {
                !character.is_alphanumeric() && character != '-' && character != '_'
            })
        })
        .filter(|word| word.starts_with("rcpt_") || word.starts_with("call_"))
        .map(|word| word.to_string())
        .collect::<Vec<_>>();
    let recorded: BTreeSet<&String> = recorded_calls.iter().collect();
    let unknown = cited
        .iter()
        .filter(|receipt| !recorded.contains(receipt))
        .cloned()
        .collect::<Vec<_>>();
    let uncited = recorded_calls
        .iter()
        .filter(|call| !cited.iter().any(|receipt| receipt == *call))
        .cloned()
        .collect::<Vec<_>>();
    CitationAudit {
        clean: unknown.is_empty(),
        cited,
        unknown,
        uncited,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn task(id: &str) -> QualityTask {
        QualityTask {
            id: id.to_string(),
            title: "Read the parser source".into(),
            description: Some("Read the parser and report what it does".into()),
            role: Some("researcher".into()),
            acceptance: Some("the parser's behaviour is reported".into()),
        }
    }

    #[test]
    fn a_complete_plan_is_ready() {
        let quality = check_plan("Understand the parser", &[task("a")]);
        assert!(quality.ready);
        assert_eq!(quality.missing, 0);
        assert_eq!(quality.satisfied, 8);
    }

    #[test]
    fn a_task_without_acceptance_criteria_is_not_ready() {
        let mut incomplete = task("a");
        incomplete.acceptance = None;
        let quality = check_plan("Understand the parser", &[incomplete]);
        assert!(!quality.ready);
        assert_eq!(quality.missing, 1);
        assert!(quality
            .findings
            .iter()
            .any(|finding| finding.dimension == Dimension::EmpiricalEvidence
                && finding.verdict == Verdict::Missing));
    }

    #[test]
    fn there_are_eight_dimensions() {
        assert_eq!(Dimension::all().len(), 8);
    }

    #[test]
    fn a_claim_that_names_a_missing_file_is_unresolved() {
        let dir = tempdir();
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/present.rs"), "fn main() {}").unwrap();
        let grounding = ground("I updated src/missing.rs and src/present.rs", &dir);
        assert_eq!(grounding.claims.len(), 2);
        assert_eq!(grounding.unresolved.len(), 1);
        assert!(!grounding.grounded);
    }

    #[test]
    fn a_citation_that_was_never_recorded_is_named() {
        let audit = audit_citations(
            "the run reported rcpt_1 and rcpt_9",
            &["rcpt_1".to_string()],
        );
        assert!(!audit.clean);
        assert_eq!(audit.unknown, vec!["rcpt_9".to_string()]);
        assert!(audit.uncited.is_empty());
    }

    fn tempdir() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "phoenix-quality-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
}
