use std::collections::BTreeSet;
use std::path::Path;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dimension {
    Clarity,
    Safety,
    Feasibility,
    Reversibility,
    ResourceIntensity,
    ArchitecturalImpact,
    EmpiricalEvidence,
    MissionAlignment,
}

impl Dimension {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Satisfied,
    Questionable,
    Missing,
}

impl Verdict {
    pub fn as_str(self) -> &'static str {
        match self {
            Verdict::Satisfied => "satisfied",
            Verdict::Questionable => "questionable",
            Verdict::Missing => "missing",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    pub task: String,
    pub dimension: Dimension,
    pub verdict: Verdict,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanQuality {
    pub findings: Vec<Finding>,
    pub satisfied: usize,
    pub questionable: usize,
    pub missing: usize,
    pub ready: bool,
    pub verdict_reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QualityTask {
    pub id: String,
    pub title: String,
    pub description: Option<String>,
    pub role: Option<String>,
    pub acceptance: Option<String>,
}

const PLACEHOLDER_WORDS: &[&str] = &["todo", "tbd", "fixme", "later", "something", "etc"];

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

const IRREVERSIBLE_WORDS: &[&str] = &["publish", "deploy", "release", "send", "post", "email"];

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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Claim {
    pub text: String,
    pub kind: ClaimKind,
    pub checked: bool,
    pub holds: bool,
    pub reason: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClaimKind {
    File,
    Number,
    Uncheckable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grounding {
    pub claims: Vec<Claim>,
    pub unresolved: Vec<String>,
    pub grounded: bool,
}

pub fn ground(result: &str, root: &Path) -> Grounding {
    let mut claims = Vec::new();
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CitationAudit {
    pub cited: Vec<String>,
    pub unknown: Vec<String>,
    pub uncited: Vec<String>,
    pub clean: bool,
}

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
