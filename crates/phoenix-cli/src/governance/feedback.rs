//! `phoenix feedback` and `phoenix decisions` — what the runtime has learned.

use anyhow::{bail, Result};
use phoenix_config::Config;

use crate::cli::{FeedbackArgs, FeedbackSubcommand};

pub async fn run(args: FeedbackArgs) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let (store, _) = crate::exec::open_store(&config, false)?;
    match args.command {
        FeedbackSubcommand::List { kind, json } => {
            let events = store.list_feedback(kind.as_deref(), 200).await?;
            if json {
                println!("{}", serde_json::to_string_pretty(&events)?);
                return Ok(());
            }
            if events.is_empty() {
                println!("The feedback ledger is empty.");
                return Ok(());
            }
            for event in events {
                let outcome = match event.success {
                    Some(true) => "ok",
                    Some(false) => "failed",
                    None => "-",
                };
                println!(
                    "{:<38} {:<16} {:<20} {:<8} {}",
                    event.id,
                    event.kind,
                    event.tool.as_deref().unwrap_or("-"),
                    outcome,
                    event.error_kind.as_deref().unwrap_or("")
                );
            }
        }
        FeedbackSubcommand::Stats => {
            let stats = store.feedback_stats(30).await?;
            println!("window:            30 day(s)");
            println!("tool executions:   {}", stats.tool_executions);
            println!("tool failures:     {}", stats.tool_failures);
            println!("tool failure rate: {:.0}%", stats.tool_failure_rate() * 100.0);
            println!("user corrections:  {}", stats.user_corrections);
            println!("provider errors:   {}", stats.provider_errors);
            println!("self-heal actions: {}", stats.self_heals);
        }
        FeedbackSubcommand::Opportunities => {
            let opportunities = store.feedback_opportunities(30).await?;
            if opportunities.is_empty() {
                println!("No opportunities were found in the last 30 days.");
                return Ok(());
            }
            for opportunity in opportunities {
                println!(
                    "{:<22} {:<20} {}",
                    opportunity.kind, opportunity.subject, opportunity.detail
                );
            }
        }
        FeedbackSubcommand::Decisions => {
            let decisions = store.list_decisions(200).await?;
            println!(
                "mode:     {}",
                config.decisions.mode
            );
            if decisions.is_empty() {
                println!("No decisions have been recorded.");
                return Ok(());
            }
            for decision in decisions {
                println!(
                    "{:<18} {:<10} {:>8} tokens  {}",
                    decision.tool,
                    if decision.is_error { "error" } else { "ok" },
                    decision.saved_tokens,
                    decision.digest
                );
            }
        }
        FeedbackSubcommand::ClearDecisions => {
            let removed = store.clear_decisions().await?;
            println!("Removed {removed} recorded decision(s).");
        }
        FeedbackSubcommand::Beliefs => {
            let beliefs = store.list_beliefs(None, 200).await?;
            if beliefs.is_empty() {
                println!("No beliefs are recorded.");
                return Ok(());
            }
            for belief in beliefs {
                println!(
                    "{:<32} {:<14} {:>5} hits  {}",
                    belief.key, belief.confidence, belief.hits, belief.value
                );
            }
        }
        FeedbackSubcommand::Verify { key } => {
            let beliefs = store.list_beliefs(None, 1000).await?;
            let Some(belief) = beliefs.iter().find(|belief| belief.key == key) else {
                bail!("no belief with key {key:?}");
            };
            let mut updated = belief.clone();
            updated.confidence = "verified".into();
            store.store_belief(&updated).await?;
            println!("Verified the belief {key}.");
        }
    }
    Ok(())
}
