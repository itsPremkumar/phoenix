//! The opt-in rubric acceptance judge.
//!
//! The evidence contract accepts a task when every criterion has exactly one bounded,
//! provenance-bearing measurement. A rubric is the operator's way of saying that some
//! criteria matter more than others, and that some criteria are optional.
//!
//! The judge is opt-in in the strict sense: without a rubric nothing is judged and
//! nothing passes. It reads the same trusted evidence records the acceptance contract
//! reads — never the model's own narrative — so enabling it cannot make acceptance
//! weaker than it was.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::acceptance::EvidenceRecord;

/// One criterion of a rubric.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RubricCriterion {
    /// The criterion's identifier. The evidence records name it.
    pub id: String,
    /// What the criterion asks for.
    pub description: String,
    /// The weight of the criterion in the score.
    #[serde(default = "one")]
    pub weight: u32,
    /// Whether the criterion has to be met for the rubric to pass.
    #[serde(default = "yes")]
    pub required: bool,
}

/// The default weight of a criterion.
fn one() -> u32 {
    1
}

/// The default requirement of a criterion.
fn yes() -> bool {
    true
}

/// A rubric.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rubric {
    /// The rubric's identifier.
    pub id: String,
    /// The criteria, in the order they were declared.
    pub criteria: Vec<RubricCriterion>,
}

/// How a criterion came out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RubricVerdict {
    /// The criterion was measured and the measurement was positive.
    Met,
    /// The criterion was measured and the measurement was negative.
    NotMet,
    /// The criterion was not measured, or was measured more than once.
    ///
    /// An unproven criterion is never a met one.
    Unproven,
}

impl RubricVerdict {
    /// The stable wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            RubricVerdict::Met => "met",
            RubricVerdict::NotMet => "not_met",
            RubricVerdict::Unproven => "unproven",
        }
    }
}

/// One criterion's finding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RubricFinding {
    /// The criterion's identifier.
    pub criterion: String,
    /// How the criterion came out.
    pub verdict: RubricVerdict,
    /// Whether the criterion was required.
    pub required: bool,
    /// The weight of the criterion.
    pub weight: u32,
    /// Why.
    pub reason: String,
}

/// The report of a rubric judgement.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RubricReport {
    /// The rubric's identifier.
    pub rubric_id: String,
    /// The findings, in the order the criteria were declared.
    pub findings: Vec<RubricFinding>,
    /// The weighted fraction of the criteria that were met, from zero to one.
    pub score: f64,
    /// Whether the rubric passed.
    pub passed: bool,
    /// Why the rubric passed or did not.
    pub reason: String,
    /// The notes the judgement produced.
    pub notes: Vec<String>,
}

/// Judge a result against a rubric.
///
/// The evidence records name the criterion they measure. A criterion with exactly one
/// record is judged by that record; a criterion with none, or with more than one, stays
/// unproven, and an unproven required criterion keeps the rubric from passing.
pub fn judge(rubric: &Rubric, records: &[EvidenceRecord]) -> RubricReport {
    let mut notes: Vec<String> = Vec::new();
    if rubric.criteria.is_empty() {
        return RubricReport {
            rubric_id: rubric.id.clone(),
            findings: Vec::new(),
            score: 0.0,
            passed: false,
            reason: "no rubric was supplied, so nothing was judged".to_string(),
            notes: vec![
                "the rubric judge is opt-in: without criteria there is nothing to judge".into(),
            ],
        };
    }

    // Two criteria with the same identifier would make the evidence ambiguous.
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    for criterion in &rubric.criteria {
        *seen.entry(criterion.id.trim()).or_insert(0) += 1;
    }
    let duplicated: Vec<&str> = seen
        .iter()
        .filter(|(_, count)| **count > 1)
        .map(|(id, _)| *id)
        .collect();
    if !duplicated.is_empty() {
        notes.push(format!(
            "the rubric declares {} criterion identifier(s) more than once; the duplicates stay unproven",
            duplicated.len()
        ));
    }

    let mut grouped: BTreeMap<String, Vec<&EvidenceRecord>> = BTreeMap::new();
    for record in records {
        grouped
            .entry(record.criterion.trim().to_string())
            .or_default()
            .push(record);
    }

    let mut findings = Vec::with_capacity(rubric.criteria.len());
    let mut total_weight: u64 = 0;
    let mut met_weight: u64 = 0;
    let mut required_unproven = 0usize;
    let mut required_not_met = 0usize;

    for criterion in &rubric.criteria {
        let id = criterion.id.trim().to_string();
        let weight = criterion.weight.max(1) as u64;
        let duplicated_id = seen.get(id.as_str()).copied().unwrap_or(0) > 1;
        let matching = grouped.get(&id).map(Vec::as_slice).unwrap_or_default();
        let (verdict, reason) = if duplicated_id {
            (
                RubricVerdict::Unproven,
                format!("the rubric declares `{id}` more than once, so its evidence is ambiguous"),
            )
        } else {
            match matching {
                [record] => {
                    let source = record.source.trim();
                    let detail = if record.detail.trim().is_empty() {
                        String::new()
                    } else {
                        format!(" — {}", record.detail.trim())
                    };
                    if record.measured {
                        (
                            RubricVerdict::Met,
                            format!("measured positively by {source}{detail}"),
                        )
                    } else {
                        (
                            RubricVerdict::NotMet,
                            format!("measured negatively by {source}{detail}"),
                        )
                    }
                }
                [] => (
                    RubricVerdict::Unproven,
                    "nothing measured this criterion".to_string(),
                ),
                many => (
                    RubricVerdict::Unproven,
                    format!(
                        "{} records claim this criterion, so it is ambiguous",
                        many.len()
                    ),
                ),
            }
        };
        total_weight += weight;
        if verdict == RubricVerdict::Met {
            met_weight += weight;
        }
        if criterion.required {
            match verdict {
                RubricVerdict::Met => {}
                RubricVerdict::NotMet => required_not_met += 1,
                RubricVerdict::Unproven => required_unproven += 1,
            }
        }
        findings.push(RubricFinding {
            criterion: id,
            verdict,
            required: criterion.required,
            weight: criterion.weight.max(1),
            reason,
        });
    }

    // Evidence for a criterion the rubric does not declare is not silently dropped.
    for id in grouped.keys() {
        if !seen.contains_key(id.as_str()) {
            notes.push(format!(
                "the evidence for `{id}` names no criterion in the rubric; it was ignored"
            ));
        }
    }

    let score = if total_weight == 0 {
        0.0
    } else {
        met_weight as f64 / total_weight as f64
    };
    let passed = required_unproven == 0 && required_not_met == 0;
    let reason = if passed {
        "every required criterion was measured and met".to_string()
    } else if required_unproven > 0 {
        format!("{required_unproven} required criterion(s) are unproven")
    } else {
        format!("{required_not_met} required criterion(s) were measured and not met")
    };
    RubricReport {
        rubric_id: rubric.id.clone(),
        findings,
        score,
        passed,
        reason,
        notes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acceptance::EvidenceKind;

    fn record(criterion: &str, measured: bool) -> EvidenceRecord {
        EvidenceRecord {
            criterion: criterion.to_string(),
            kind: EvidenceKind::TestExitReport,
            measured,
            source: "cargo test --test parser".to_string(),
            scope: "crates/parser".to_string(),
            detail: String::new(),
            recorded_at: 1_700_000_000,
        }
    }

    fn rubric() -> Rubric {
        Rubric {
            id: "parser".to_string(),
            criteria: vec![
                RubricCriterion {
                    id: "compiles".to_string(),
                    description: "the parser compiles".to_string(),
                    weight: 2,
                    required: true,
                },
                RubricCriterion {
                    id: "handles-empty".to_string(),
                    description: "the parser handles empty input".to_string(),
                    weight: 3,
                    required: true,
                },
                RubricCriterion {
                    id: "is-documented".to_string(),
                    description: "the parser is documented".to_string(),
                    weight: 1,
                    required: false,
                },
            ],
        }
    }

    #[test]
    fn a_rubric_passes_when_every_required_criterion_is_met() {
        let report = judge(
            &rubric(),
            &[
                record("compiles", true),
                record("handles-empty", true),
                record("is-documented", true),
            ],
        );
        assert!(report.passed);
        assert_eq!(report.score, 1.0);
    }

    #[test]
    fn an_unproven_required_criterion_keeps_the_rubric_from_passing() {
        let report = judge(&rubric(), &[record("compiles", true)]);
        assert!(!report.passed);
        assert!(report
            .findings
            .iter()
            .any(|finding| finding.criterion == "handles-empty"
                && finding.verdict == RubricVerdict::Unproven));
    }

    #[test]
    fn an_optional_criterion_that_fails_lowers_the_score_without_failing_the_rubric() {
        let report = judge(
            &rubric(),
            &[
                record("compiles", true),
                record("handles-empty", true),
                record("is-documented", false),
            ],
        );
        assert!(report.passed);
        assert!((report.score - 5.0 / 6.0).abs() < 1e-9);
    }

    #[test]
    fn an_empty_rubric_judges_nothing_and_passes_nothing() {
        let report = judge(
            &Rubric {
                id: "empty".to_string(),
                criteria: Vec::new(),
            },
            &[record("compiles", true)],
        );
        assert!(!report.passed);
        assert!(report.findings.is_empty());
    }

    #[test]
    fn two_records_for_one_criterion_leave_it_unproven() {
        let report = judge(
            &rubric(),
            &[
                record("compiles", true),
                record("compiles", false),
                record("handles-empty", true),
                record("is-documented", true),
            ],
        );
        assert!(!report.passed);
        let finding = report
            .findings
            .iter()
            .find(|finding| finding.criterion == "compiles")
            .unwrap();
        assert_eq!(finding.verdict, RubricVerdict::Unproven);
    }
}
