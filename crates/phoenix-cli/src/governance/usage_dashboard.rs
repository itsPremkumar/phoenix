//! `phoenix usage` — the token and cost report.
//!
//! The report answers the question a token bill raises: *what was the money spent on?*
//! It groups the usage by model, by day, and by the kind of work the session did, and it
//! reports the share of the tokens that came from the prompt cache.

use anyhow::{Result, bail};
use phoenix_config::{Config, ConfigError};
use phoenix_observability::UsagePeriod;
use phoenix_storage_surrealdb::UsageRepository;

use crate::cli::UsageArgs;

pub async fn run(args: UsageArgs) -> Result<()> {
    let config = match Config::load() {
        Ok(config) => config,
        Err(ConfigError::NotFound(_)) => Config::default(),
        Err(error) => return Err(error.into()),
    };
    let Some(period) = UsagePeriod::parse(&args.period) else {
        bail!(
            "{:?} is not a period; use today, week, month or all",
            args.period
        );
    };
    let now = chrono::Utc::now();
    let since = period.start(now);
    let dashboard = match config.database.engine {
        phoenix_config::DatabaseEngine::Sqlite => {
            let (store, _) = crate::exec::open_store(&config, false)?;
            store.dashboard(since, 500).await?
        }
        phoenix_config::DatabaseEngine::Surreal => {
            let surreal =
                phoenix_storage_surrealdb::SurrealConfig::from_settings(&config.database.surreal)
                    .map_err(anyhow::Error::msg)?;
            let repositories =
                phoenix_storage_surrealdb::SurrealRepositories::open(&surreal, "local").await?;
            repositories.usage.dashboard(since, 500).await?
        }
    };
    let model_rows = dashboard.by_model;
    let daily_rows = dashboard.by_day;
    let sessions = dashboard.sessions;

    let input_tokens: i64 = model_rows.iter().map(|row| row.input_tokens).sum();
    let output_tokens: i64 = model_rows.iter().map(|row| row.output_tokens).sum();
    let cached_input_tokens: i64 = model_rows.iter().map(|row| row.cached_input_tokens).sum();
    let cost_micros: i64 = model_rows.iter().map(|row| row.cost_micros).sum();
    let requests: i64 = model_rows.iter().map(|row| row.requests).sum();
    let efficiency = phoenix_observability::cache_efficiency(input_tokens, cached_input_tokens);

    if args.json {
        let payload = serde_json::json!({
            "period": period.as_str(),
            "requests": requests,
            "input_tokens": input_tokens,
            "output_tokens": output_tokens,
            "cached_input_tokens": cached_input_tokens,
            "cache_efficiency": efficiency,
            "cost_micros": cost_micros,
            "models": model_rows.iter().map(|row| serde_json::json!({
                "provider": row.provider,
                "model": row.model,
                "requests": row.requests,
                "input_tokens": row.input_tokens,
                "output_tokens": row.output_tokens,
                "cached_input_tokens": row.cached_input_tokens,
                "cache_efficiency": phoenix_observability::cache_efficiency(row.input_tokens, row.cached_input_tokens),
                "cost_micros": row.cost_micros,
            })).collect::<Vec<_>>(),
            "daily": daily_rows.iter().map(|row| serde_json::json!({
                "day": row.day,
                "requests": row.requests,
                "cost_micros": row.cost_micros,
            })).collect::<Vec<_>>(),
        });
        println!("{}", serde_json::to_string_pretty(&payload)?);
        return Ok(());
    }

    println!("period:        {}", period.as_str());
    println!("requests:      {requests}");
    println!("input tokens:  {input_tokens}");
    println!("output tokens: {output_tokens}");
    println!(
        "cache:         {cached_input_tokens} ({:.0}% of the input)",
        efficiency * 100.0
    );
    println!("cost:          ${:.4}", cost_micros as f64 / 1_000_000.0);

    if model_rows.is_empty() {
        println!("\nNo usage was recorded in this period.");
        return Ok(());
    }

    println!("\nby model:");
    println!(
        "{:<32} {:>6} {:>12} {:>12} {:>7} {:>11}",
        "MODEL", "REQS", "INPUT", "OUTPUT", "CACHE", "COST"
    );
    for row in &model_rows {
        println!(
            "{:<32} {:>6} {:>12} {:>12} {:>6.0}% {:>11}",
            format!("{}/{}", row.provider, row.model),
            row.requests,
            row.input_tokens,
            row.output_tokens,
            phoenix_observability::cache_efficiency(row.input_tokens, row.cached_input_tokens)
                * 100.0,
            format!("${:.4}", row.cost_micros as f64 / 1_000_000.0),
        );
    }

    // The categories.
    let mut categories: Vec<(phoenix_observability::SessionCategory, i64, i64, i64)> = Vec::new();
    for session in &sessions {
        let classification = phoenix_observability::classify(&session.text);
        match categories
            .iter_mut()
            .find(|entry| entry.0 == classification.category)
        {
            Some(entry) => {
                entry.1 += 1;
                entry.2 += session.input_tokens;
                entry.3 += session.cost_micros;
            }
            None => categories.push((
                classification.category,
                1,
                session.input_tokens,
                session.cost_micros,
            )),
        }
    }
    categories.sort_by(|left, right| right.3.cmp(&left.3));
    if !categories.is_empty() {
        println!("\nby kind of work:");
        println!(
            "{:<16} {:>8} {:>12} {:>11}",
            "KIND", "SESSIONS", "INPUT", "COST"
        );
        for (category, count, input, cost) in &categories {
            println!(
                "{:<16} {:>8} {:>12} {:>11}",
                category.as_str(),
                count,
                input,
                format!("${:.4}", *cost as f64 / 1_000_000.0),
            );
        }
        println!(
            "\n(The kind is a heuristic over the session's words; it is a hint, not a \
             measurement.)"
        );
    }

    if !daily_rows.is_empty() {
        println!("\nby day:");
        for row in &daily_rows {
            println!(
                "  {}  {:>6} requests  {:>10}",
                row.day,
                row.requests,
                format!("${:.4}", row.cost_micros as f64 / 1_000_000.0),
            );
        }
    }
    Ok(())
}
