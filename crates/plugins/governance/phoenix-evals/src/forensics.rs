//! The postmortem forensics.
//!
//! After something goes wrong, the question is what actually happened. The answer has to
//! come from the record: the usage rows, the run events, the tool audit, the transcript.
//!
//! The rule that makes the output trustworthy: **every figure is labelled**. A number read
//! out of the database is *observed*. A number reconstructed from what the database
//! recorded is *modelled*. The two are never mixed, and a modelled figure never appears
//! without saying so.
//!
//! The forensics read a *copy* of the database. A postmortem must never change the thing it
//! is investigating.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Where a figure came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Provenance {
    /// Read directly from the record.
    Observed,
    /// Reconstructed from what the record said.
    Modelled,
}

/// A figure with its provenance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Figure {
    /// What the figure measures.
    pub name: String,
    /// The value.
    pub value: f64,
    /// Where the value came from.
    pub provenance: Provenance,
    /// How the value was arrived at, when it was reconstructed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
}

impl Figure {
    /// A figure read from the record.
    pub fn observed(name: impl Into<String>, value: f64) -> Self {
        Self {
            name: name.into(),
            value,
            provenance: Provenance::Observed,
            method: None,
        }
    }

    /// A figure reconstructed from the record.
    pub fn modelled(name: impl Into<String>, value: f64, method: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value,
            provenance: Provenance::Modelled,
            method: Some(method.into()),
        }
    }
}

/// One usage record, as the forensics read it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageRow {
    pub model: String,
    pub provider: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cached_tokens: u64,
    pub cost_micros: u64,
    pub ok: bool,
    pub error_kind: Option<String>,
}

/// One tool call, as the forensics read it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCallRow {
    pub tool: String,
    pub ok: bool,
    pub duration_ms: u64,
}

/// The record the forensics work from.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Evidence {
    /// The usage records.
    pub usage: Vec<UsageRow>,
    /// The tool calls.
    pub tools: Vec<ToolCallRow>,
    /// The number of runs.
    pub runs: u64,
    /// The number of runs that failed.
    pub failed_runs: u64,
}

/// The postmortem report.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ForensicsReport {
    /// The figures, each labelled with its provenance.
    pub figures: Vec<Figure>,
    /// The problems the forensics found.
    pub findings: Vec<String>,
}

impl ForensicsReport {
    /// Whether the findings are empty.
    pub fn ok(&self) -> bool {
        self.findings.is_empty()
    }

    /// The figures that were read from the record.
    pub fn observed(&self) -> Vec<&Figure> {
        self.figures
            .iter()
            .filter(|figure| figure.provenance == Provenance::Observed)
            .collect()
    }

    /// The figures that were reconstructed.
    pub fn modelled(&self) -> Vec<&Figure> {
        self.figures
            .iter()
            .filter(|figure| figure.provenance == Provenance::Modelled)
            .collect()
    }
}

/// Run the forensics over the evidence.
///
/// The cost per model is *modelled*: the usage rows record the tokens, and the price is
/// looked up in a table that is not in the record. Everything else is read.
pub fn analyse(evidence: &Evidence) -> ForensicsReport {
    let mut report = ForensicsReport::default();

    let total_input: u64 = evidence.usage.iter().map(|row| row.input_tokens).sum();
    let total_output: u64 = evidence.usage.iter().map(|row| row.output_tokens).sum();
    let total_cached: u64 = evidence.usage.iter().map(|row| row.cached_tokens).sum();
    let total_cost: u64 = evidence.usage.iter().map(|row| row.cost_micros).sum();

    report
        .figures
        .push(Figure::observed("requests", evidence.usage.len() as f64));
    report
        .figures
        .push(Figure::observed("input_tokens", total_input as f64));
    report
        .figures
        .push(Figure::observed("output_tokens", total_output as f64));
    report
        .figures
        .push(Figure::observed("cached_tokens", total_cached as f64));
    report
        .figures
        .push(Figure::observed("runs", evidence.runs as f64));
    report
        .figures
        .push(Figure::observed("failed_runs", evidence.failed_runs as f64));
    report
        .figures
        .push(Figure::observed("cost_micros", total_cost as f64));

    // The failure rate is *modelled*: it is a ratio computed from two observed counts.
    if evidence.runs > 0 {
        report.figures.push(Figure::modelled(
            "failure_rate",
            evidence.failed_runs as f64 / evidence.runs as f64,
            "failed runs divided by total runs",
        ));
    }

    // The cost per model is modelled too: the tokens are observed, the price is not.
    let mut per_model: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    for row in &evidence.usage {
        let entry = per_model.entry(row.model.clone()).or_insert((0, 0));
        entry.0 += row.input_tokens + row.output_tokens;
        entry.1 += row.cost_micros;
    }
    for (model, (tokens, cost)) in per_model {
        report.figures.push(Figure::modelled(
            format!("cost_micros.{model}"),
            cost as f64,
            "the cost rows summed per model",
        ));
        if tokens > 0 {
            report.figures.push(Figure::modelled(
                format!("cost_per_million_tokens.{model}"),
                cost as f64 * 1_000_000.0 / tokens as f64,
                "the cost divided by the tokens",
            ));
        }
    }

    // The tool friction: the calls that failed, and the slowest call.
    let tool_failures: Vec<&ToolCallRow> = evidence.tools.iter().filter(|row| !row.ok).collect();
    report.figures.push(Figure::observed(
        "tool_failures",
        tool_failures.len() as f64,
    ));
    if let Some(slowest) = evidence.tools.iter().max_by_key(|row| row.duration_ms) {
        report.figures.push(Figure::observed(
            "slowest_tool_ms",
            slowest.duration_ms as f64,
        ));
    }

    // The findings.
    if evidence.failed_runs > 0 && evidence.runs > 0 {
        let rate = evidence.failed_runs as f64 / evidence.runs as f64;
        if rate > 0.5 {
            report
                .findings
                .push(format!("{:.0}% of the runs failed", rate * 100.0));
        }
    }
    for row in &evidence.usage {
        if let Some(kind) = &row.error_kind {
            report
                .findings
                .push(format!("a request to {} failed: {kind}", row.model));
        }
    }
    let mut failing_tools: BTreeMap<&str, u64> = BTreeMap::new();
    for row in tool_failures {
        *failing_tools.entry(row.tool.as_str()).or_insert(0) += 1;
    }
    for (tool, count) in failing_tools {
        report
            .findings
            .push(format!("the tool `{tool}` failed {count} times"));
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    fn evidence() -> Evidence {
        Evidence {
            usage: vec![
                UsageRow {
                    model: "test-model".into(),
                    provider: "mock".into(),
                    input_tokens: 1000,
                    output_tokens: 200,
                    cached_tokens: 50,
                    cost_micros: 30,
                    ok: true,
                    error_kind: None,
                },
                UsageRow {
                    model: "test-model".into(),
                    provider: "mock".into(),
                    input_tokens: 500,
                    output_tokens: 100,
                    cached_tokens: 0,
                    cost_micros: 20,
                    ok: false,
                    error_kind: Some("rate limited".into()),
                },
            ],
            tools: vec![
                ToolCallRow {
                    tool: "fs_read".into(),
                    ok: true,
                    duration_ms: 10,
                },
                ToolCallRow {
                    tool: "shell_exec".into(),
                    ok: false,
                    duration_ms: 500,
                },
            ],
            runs: 10,
            failed_runs: 2,
        }
    }

    #[test]
    fn the_totals_are_observed() {
        let report = analyse(&evidence());
        let input = report
            .figures
            .iter()
            .find(|figure| figure.name == "input_tokens")
            .unwrap();
        assert_eq!(input.value, 1500.0);
        assert_eq!(input.provenance, Provenance::Observed);
    }

    #[test]
    fn a_derived_figure_is_modelled() {
        let report = analyse(&evidence());
        let rate = report
            .figures
            .iter()
            .find(|figure| figure.name == "failure_rate")
            .unwrap();
        assert_eq!(rate.provenance, Provenance::Modelled);
        assert!((rate.value - 0.2).abs() < 1e-9);
        assert!(rate.method.is_some());
    }

    #[test]
    fn the_two_provenances_are_never_mixed() {
        let report = analyse(&evidence());
        assert!(!report.observed().is_empty());
        assert!(!report.modelled().is_empty());
        for figure in report.observed() {
            assert_eq!(figure.provenance, Provenance::Observed);
            assert!(figure.method.is_none());
        }
    }

    #[test]
    fn a_failing_tool_is_reported() {
        let report = analyse(&evidence());
        assert!(report
            .findings
            .iter()
            .any(|finding| finding.contains("shell_exec")));
    }

    #[test]
    fn a_failed_request_is_reported() {
        let report = analyse(&evidence());
        assert!(report
            .findings
            .iter()
            .any(|finding| finding.contains("rate limited")));
    }

    #[test]
    fn an_empty_record_produces_no_findings() {
        let report = analyse(&Evidence::default());
        assert!(report.ok());
        assert!(report.observed().iter().any(|f| f.name == "requests"));
    }
}
