use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Provenance {
    Observed,
    Modelled,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Figure {
    pub name: String,
    pub value: f64,
    pub provenance: Provenance,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
}

impl Figure {
    pub fn observed(name: impl Into<String>, value: f64) -> Self {
        Self {
            name: name.into(),
            value,
            provenance: Provenance::Observed,
            method: None,
        }
    }

    pub fn modelled(name: impl Into<String>, value: f64, method: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value,
            provenance: Provenance::Modelled,
            method: Some(method.into()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageRow {
    pub model: String,
    pub provider: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cached_tokens: u64,
    /// AL-06: `None` means no price was known — never a measured zero.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_micros: Option<u64>,
    #[serde(default)]
    pub cost_unknown: bool,
    pub ok: bool,
    pub error_kind: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCallRow {
    pub tool: String,
    pub ok: bool,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Evidence {
    pub usage: Vec<UsageRow>,
    pub tools: Vec<ToolCallRow>,
    pub runs: u64,
    pub failed_runs: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ForensicsReport {
    pub figures: Vec<Figure>,
    pub findings: Vec<String>,
}

impl ForensicsReport {
    pub fn ok(&self) -> bool {
        self.findings.is_empty()
    }

    pub fn observed(&self) -> Vec<&Figure> {
        self.figures
            .iter()
            .filter(|figure| figure.provenance == Provenance::Observed)
            .collect()
    }

    pub fn modelled(&self) -> Vec<&Figure> {
        self.figures
            .iter()
            .filter(|figure| figure.provenance == Provenance::Modelled)
            .collect()
    }
}

pub fn analyse(evidence: &Evidence) -> ForensicsReport {
    let mut report = ForensicsReport::default();

    let total_input: u64 = evidence.usage.iter().map(|row| row.input_tokens).sum();
    let total_output: u64 = evidence.usage.iter().map(|row| row.output_tokens).sum();
    let total_cached: u64 = evidence.usage.iter().map(|row| row.cached_tokens).sum();
    // AL-06: only priced rows contribute to the sum; unknown cost is counted
    // and disclosed instead of being folded in as a measured zero.
    let total_cost: u64 = evidence
        .usage
        .iter()
        .filter_map(|row| row.cost_micros)
        .sum();
    let unpriced: usize = evidence
        .usage
        .iter()
        .filter(|row| row.cost_unknown || row.cost_micros.is_none())
        .count();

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
    report
        .figures
        .push(Figure::observed("cost_unknown", unpriced as f64));
    if unpriced > 0 {
        report.findings.push(format!(
            "{unpriced} usage observation(s) had no known price; cost figures exclude them"
        ));
    }

    if evidence.runs > 0 {
        report.figures.push(Figure::modelled(
            "failure_rate",
            evidence.failed_runs as f64 / evidence.runs as f64,
            "failed runs divided by total runs",
        ));
    }

    let mut per_model: BTreeMap<String, (u64, u64, bool)> = BTreeMap::new();
    for row in &evidence.usage {
        let entry = per_model.entry(row.model.clone()).or_insert((0, 0, false));
        entry.0 += row.input_tokens + row.output_tokens;
        match row.cost_micros {
            Some(cost) => entry.1 += cost,
            None => entry.2 = true,
        }
        entry.2 |= row.cost_unknown;
    }
    for (model, (tokens, cost, unknown)) in per_model {
        report.figures.push(Figure::modelled(
            format!("cost_micros.{model}"),
            cost as f64,
            if unknown {
                "the priced rows summed per model; some rows had no known price"
            } else {
                "the cost rows summed per model"
            },
        ));
        if tokens > 0 {
            report.figures.push(Figure::modelled(
                format!("cost_per_million_tokens.{model}"),
                cost as f64 * 1_000_000.0 / tokens as f64,
                if unknown {
                    "the known cost divided by all the tokens; some rows were unpriced"
                } else {
                    "the cost divided by the tokens"
                },
            ));
        }
    }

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
                    cost_micros: Some(30),
                    cost_unknown: false,
                    ok: true,
                    error_kind: None,
                },
                UsageRow {
                    model: "test-model".into(),
                    provider: "mock".into(),
                    input_tokens: 500,
                    output_tokens: 100,
                    cached_tokens: 0,
                    cost_micros: Some(20),
                    cost_unknown: false,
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
    fn an_unpriced_observation_is_disclosed_not_counted_as_zero() {
        let mut evidence = evidence();
        evidence.usage.push(UsageRow {
            model: "unpriced-model".into(),
            provider: "mock".into(),
            input_tokens: 10,
            output_tokens: 5,
            cached_tokens: 0,
            cost_micros: None,
            cost_unknown: true,
            ok: true,
            error_kind: None,
        });
        let report = analyse(&evidence);

        let cost = report
            .figures
            .iter()
            .find(|figure| figure.name == "cost_micros")
            .unwrap();
        assert_eq!(cost.value, 50.0, "only the two priced rows are summed");
        let unknown = report
            .figures
            .iter()
            .find(|figure| figure.name == "cost_unknown")
            .unwrap();
        assert_eq!(unknown.value, 1.0);
        assert!(report
            .findings
            .iter()
            .any(|finding| finding.contains("no known price")));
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
