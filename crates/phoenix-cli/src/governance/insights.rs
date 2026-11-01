//! `phoenix insights` — what the provider journal says about the runs.
//!
//! This is an offline report over `usage_records`: requests, failures, tokens, cache hits,
//! cost and latency, grouped by provider and by model. It never guesses a number: a cost of
//! zero means the provider did not report one, and the report says `n/a` rather than `$0.00`
//! when no call has a price.

use std::collections::BTreeMap;

use anyhow::Result;
use phoenix_storage_surrealdb::UsageRecord;

use crate::cli::InsightsArgs;

/// One provider's or model's share of the journal.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Group {
    pub name: String,
    pub requests: u64,
    pub failures: u64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cached_tokens: i64,
    pub cost_micros: i64,
    /// The mean latency of the successful calls, in milliseconds.
    pub mean_latency_ms: u64,
    /// The 95th percentile latency of the successful calls, in milliseconds.
    pub p95_latency_ms: u64,
}

impl Group {
    fn record(&mut self, record: &UsageRecord) {
        self.requests += 1;
        if !record.ok {
            self.failures += 1;
        }
        self.input_tokens += record.input_tokens.max(0);
        self.output_tokens += record.output_tokens.max(0);
        self.cached_tokens += record.cached.unwrap_or(0).max(0);
        self.cost_micros += record.cost_micros.max(0);
    }
}

/// The whole report.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct InsightsReport {
    pub requests: u64,
    pub failures: u64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cached_tokens: i64,
    pub reasoning_tokens: i64,
    pub cost_micros: i64,
    /// The share of input tokens that came from the provider's cache.
    pub cache_hit_rate: f64,
    /// The share of calls that failed.
    pub failure_rate: f64,
    /// The 95th percentile latency of the successful calls.
    pub p95_latency_ms: u64,
    pub by_provider: Vec<Group>,
    pub by_model: Vec<Group>,
    pub slowest: Vec<SlowCall>,
}

/// One slow call, kept for the "where did the time go" question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlowCall {
    pub provider: String,
    pub model: String,
    pub latency_ms: i64,
    pub ts: String,
}

/// Build a report from the journal records.
pub fn build(records: &[UsageRecord]) -> InsightsReport {
    let mut report = InsightsReport::default();
    let mut providers: BTreeMap<String, Group> = BTreeMap::new();
    let mut models: BTreeMap<String, Group> = BTreeMap::new();
    let mut latencies: Vec<i64> = Vec::new();
    let mut provider_latencies: BTreeMap<String, Vec<i64>> = BTreeMap::new();
    let mut model_latencies: BTreeMap<String, Vec<i64>> = BTreeMap::new();
    for record in records {
        report.requests += 1;
        if !record.ok {
            report.failures += 1;
        }
        report.input_tokens += record.input_tokens.max(0);
        report.output_tokens += record.output_tokens.max(0);
        report.cached_tokens += record.cached.unwrap_or(0).max(0);
        report.reasoning_tokens += record.reasoning.unwrap_or(0).max(0);
        report.cost_micros += record.cost_micros.max(0);
        providers
            .entry(record.provider.clone())
            .or_insert_with(|| Group {
                name: record.provider.clone(),
                ..Group::default()
            })
            .record(record);
        models
            .entry(record.model.clone())
            .or_insert_with(|| Group {
                name: record.model.clone(),
                ..Group::default()
            })
            .record(record);
        if record.ok {
            let latency = record.latency_ms.max(0);
            latencies.push(latency);
            provider_latencies
                .entry(record.provider.clone())
                .or_default()
                .push(latency);
            model_latencies
                .entry(record.model.clone())
                .or_default()
                .push(latency);
        }
    }
    if !records.is_empty() {
        report.failure_rate = report.failures as f64 / report.requests as f64;
    }
    if report.input_tokens > 0 {
        report.cache_hit_rate = report.cached_tokens as f64 / report.input_tokens as f64;
    }
    report.p95_latency_ms = percentile(&latencies, 95);
    for (name, values) in provider_latencies {
        if let Some(group) = providers.get_mut(&name) {
            group.mean_latency_ms = mean(&values);
            group.p95_latency_ms = percentile(&values, 95);
        }
    }
    for (name, values) in model_latencies {
        if let Some(group) = models.get_mut(&name) {
            group.mean_latency_ms = mean(&values);
            group.p95_latency_ms = percentile(&values, 95);
        }
    }
    report.by_provider = providers.into_values().collect();
    report.by_provider.sort_by(|a, b| {
        b.cost_micros
            .cmp(&a.cost_micros)
            .then_with(|| b.requests.cmp(&a.requests))
            .then_with(|| a.name.cmp(&b.name))
    });
    report.by_model = models.into_values().collect();
    report.by_model.sort_by(|a, b| {
        b.cost_micros
            .cmp(&a.cost_micros)
            .then_with(|| b.requests.cmp(&a.requests))
            .then_with(|| a.name.cmp(&b.name))
    });
    let mut slowest: Vec<SlowCall> = records
        .iter()
        .filter(|record| record.ok)
        .map(|record| SlowCall {
            provider: record.provider.clone(),
            model: record.model.clone(),
            latency_ms: record.latency_ms.max(0),
            ts: record.ts.clone(),
        })
        .collect();
    slowest.sort_by(|a, b| b.latency_ms.cmp(&a.latency_ms));
    slowest.truncate(5);
    report.slowest = slowest;
    report
}

fn mean(values: &[i64]) -> u64 {
    if values.is_empty() {
        return 0;
    }
    (values.iter().sum::<i64>() as f64 / values.len() as f64).round() as u64
}

/// Nearest-rank percentile. An empty series has no percentile, which is `0` here.
pub fn percentile(values: &[i64], percentile: u8) -> u64 {
    if values.is_empty() {
        return 0;
    }
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    let rank = ((percentile as f64 / 100.0) * sorted.len() as f64).ceil() as usize;
    let index = rank.saturating_sub(1).min(sorted.len() - 1);
    sorted[index].max(0) as u64
}

/// Render a report as text.
pub fn render(report: &InsightsReport) -> String {
    if report.requests == 0 {
        return "No provider usage has been recorded yet.".into();
    }
    let mut lines = Vec::new();
    lines.push(format!(
        "{} request(s), {} failure(s), {} input / {} output tokens",
        report.requests, report.failures, report.input_tokens, report.output_tokens
    ));
    lines.push(format!(
        "cache: {:.1}% of input; cost: {}; p95 latency: {} ms",
        report.cache_hit_rate * 100.0,
        render_cost(report.cost_micros),
        report.p95_latency_ms
    ));
    if !report.by_provider.is_empty() {
        lines.push(String::new());
        lines.push(format!(
            "{:<20} {:>8} {:>8} {:>12} {:>12} {:>10} {:>9}",
            "PROVIDER", "REQS", "FAILED", "IN", "OUT", "COST", "P95"
        ));
        for group in &report.by_provider {
            lines.push(format!(
                "{:<20} {:>8} {:>8} {:>12} {:>12} {:>10} {:>7} ms",
                group.name,
                group.requests,
                group.failures,
                group.input_tokens,
                group.output_tokens,
                render_cost(group.cost_micros),
                group.p95_latency_ms
            ));
        }
    }
    if !report.by_model.is_empty() {
        lines.push(String::new());
        lines.push(format!(
            "{:<32} {:>8} {:>12} {:>12} {:>10}",
            "MODEL", "REQS", "IN", "OUT", "COST"
        ));
        for group in &report.by_model {
            lines.push(format!(
                "{:<32} {:>8} {:>12} {:>12} {:>10}",
                group.name,
                group.requests,
                group.input_tokens,
                group.output_tokens,
                render_cost(group.cost_micros)
            ));
        }
    }
    if !report.slowest.is_empty() {
        lines.push(String::new());
        lines.push("Slowest successful calls:".into());
        for call in &report.slowest {
            lines.push(format!(
                "  {} ms  {} / {}  {}",
                call.latency_ms, call.provider, call.model, call.ts
            ));
        }
    }
    lines.join("\n")
}

/// Render micro-dollars, saying `n/a` when no call carried a price.
fn render_cost(micros: i64) -> String {
    if micros <= 0 {
        return "n/a".into();
    }
    format!("${:.4}", micros as f64 / 1_000_000.0)
}

/// Run `phoenix insights`.
pub async fn run(args: InsightsArgs) -> Result<()> {
    // Keep the default config when no file exists, but never treat a malformed file as
    // an instruction to select the default SQLite database.
    let config = match phoenix_config::Config::load() {
        Ok(config) => config,
        Err(phoenix_config::ConfigError::NotFound(_)) => phoenix_config::Config::default(),
        Err(error) => return Err(error.into()),
    };
    let records = match config.database.engine {
        phoenix_config::DatabaseEngine::Sqlite => {
            let store = phoenix_storage_surrealdb::Store::new(std::path::Path::new(&config.database.url))
                .map_err(|error| anyhow::anyhow!(error.public_message()))?;
            phoenix_storage_surrealdb::UsageRepository::list_usage_records(
                &store,
                args.run.clone(),
                args.limit.clamp(1, 500),
            )
            .await
            .map_err(|error| anyhow::anyhow!(error.public_message()))?
        }
        phoenix_config::DatabaseEngine::Surreal => {
            let surreal =
                phoenix_storage_surrealdb::SurrealConfig::from_settings(&config.database.surreal)
                    .map_err(anyhow::Error::msg)?;
            let repositories =
                phoenix_storage_surrealdb::SurrealRepositories::open(&surreal, "local").await?;
            repositories
                .usage
                .list_usage_records(args.run.clone(), args.limit.clamp(1, 500))
                .await
                .map_err(|error| anyhow::anyhow!(error.public_message()))?
        }
    };
    let report = build(&records);
    if args.json {
        let payload = serde_json::json!({
            "requests": report.requests,
            "failures": report.failures,
            "input_tokens": report.input_tokens,
            "output_tokens": report.output_tokens,
            "cached_tokens": report.cached_tokens,
            "reasoning_tokens": report.reasoning_tokens,
            "cost_micros": report.cost_micros,
            "cache_hit_rate": report.cache_hit_rate,
            "failure_rate": report.failure_rate,
            "p95_latency_ms": report.p95_latency_ms,
            "by_provider": report.by_provider.iter().map(|group| serde_json::json!({
                "name": group.name,
                "requests": group.requests,
                "failures": group.failures,
                "input_tokens": group.input_tokens,
                "output_tokens": group.output_tokens,
                "cached_tokens": group.cached_tokens,
                "cost_micros": group.cost_micros,
                "mean_latency_ms": group.mean_latency_ms,
                "p95_latency_ms": group.p95_latency_ms,
            })).collect::<Vec<_>>(),
            "by_model": report.by_model.iter().map(|group| serde_json::json!({
                "name": group.name,
                "requests": group.requests,
                "failures": group.failures,
                "input_tokens": group.input_tokens,
                "output_tokens": group.output_tokens,
                "cached_tokens": group.cached_tokens,
                "cost_micros": group.cost_micros,
                "mean_latency_ms": group.mean_latency_ms,
                "p95_latency_ms": group.p95_latency_ms,
            })).collect::<Vec<_>>(),
            "slowest": report.slowest.iter().map(|call| serde_json::json!({
                "provider": call.provider,
                "model": call.model,
                "latency_ms": call.latency_ms,
                "ts": call.ts,
            })).collect::<Vec<_>>(),
        });
        println!("{}", serde_json::to_string_pretty(&payload)?);
    } else {
        println!("{}", render(&report));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(provider: &str, model: &str, latency: i64) -> UsageRecord {
        UsageRecord {
            id: format!("u-{provider}-{model}-{latency}"),
            ts: "2026-01-01T00:00:00Z".into(),
            provider: provider.into(),
            model: model.into(),
            run_id: Some("r1".into()),
            input_tokens: 100,
            output_tokens: 20,
            cached: Some(40),
            reasoning: Some(5),
            cost_micros: 1_000,
            latency_ms: latency,
            ok: true,
            error_kind: None,
        }
    }

    #[test]
    fn an_empty_journal_says_so() {
        let report = build(&[]);
        assert_eq!(report.requests, 0);
        assert!(render(&report).contains("No provider usage"));
    }

    #[test]
    fn totals_are_summed() {
        let report = build(&[record("openai", "gpt", 100), record("openai", "gpt", 300)]);
        assert_eq!(report.requests, 2);
        assert_eq!(report.input_tokens, 200);
        assert_eq!(report.output_tokens, 40);
        assert_eq!(report.cached_tokens, 80);
        assert_eq!(report.reasoning_tokens, 10);
        assert_eq!(report.cost_micros, 2_000);
        assert!((report.cache_hit_rate - 0.4).abs() < 1e-9);
    }

    #[test]
    fn a_failed_call_counts_but_contributes_no_latency() {
        let mut failed = record("openai", "gpt", 9_000);
        failed.ok = false;
        failed.error_kind = Some("rate_limit".into());
        let report = build(&[record("openai", "gpt", 100), failed]);
        assert_eq!(report.requests, 2);
        assert_eq!(report.failures, 1);
        assert!((report.failure_rate - 0.5).abs() < 1e-9);
        assert_eq!(report.p95_latency_ms, 100);
    }

    #[test]
    fn calls_are_grouped_by_provider_and_model() {
        let report = build(&[
            record("openai", "gpt", 100),
            record("openai", "gpt", 200),
            record("anthropic", "claude", 300),
        ]);
        assert_eq!(report.by_provider.len(), 2);
        let openai = report
            .by_provider
            .iter()
            .find(|group| group.name == "openai")
            .unwrap();
        assert_eq!(openai.requests, 2);
        assert_eq!(openai.mean_latency_ms, 150);
        assert_eq!(report.by_model.len(), 2);
    }

    #[test]
    fn the_percentile_uses_the_nearest_rank() {
        let values: Vec<i64> = (1..=100).collect();
        assert_eq!(percentile(&values, 50), 50);
        assert_eq!(percentile(&values, 95), 95);
        assert_eq!(percentile(&[], 95), 0);
        assert_eq!(percentile(&[7], 95), 7);
    }

    #[test]
    fn an_unpriced_journal_says_na() {
        let mut free = record("local", "model", 10);
        free.cost_micros = 0;
        let report = build(&[free]);
        assert!(render(&report).contains("n/a"));
        assert!(!render(&report).contains("$0.0000"));
    }

    #[test]
    fn the_slowest_calls_are_capped_and_sorted() {
        let report = build(
            &(1..=10)
                .map(|index| record("openai", "gpt", index * 10))
                .collect::<Vec<_>>(),
        );
        assert_eq!(report.slowest.len(), 5);
        assert_eq!(report.slowest[0].latency_ms, 100);
        assert!(report
            .slowest
            .windows(2)
            .all(|pair| pair[0].latency_ms >= pair[1].latency_ms));
    }
}
