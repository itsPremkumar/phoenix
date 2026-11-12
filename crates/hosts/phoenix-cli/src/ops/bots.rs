//! `phoenix bots` — the bot fleet, from the terminal.
//!
//! The slash-command catalogue has said "the bot roster" for a while, with no
//! command behind it. A bot that only exists in a database and a browser tab
//! is not something an operator can work with, so the roster gets a command.
//!
//! Every fact here comes from the bot crate's own service, which is the one
//! implementation. The command does not read the rows itself, so it cannot
//! drift from what the panel shows.

use anyhow::Result;
use phoenix_bot::BotService;
use serde_json::json;
use std::sync::Arc;

use crate::cli::{BotsArgs, BotsSubcommand};

/// Run `phoenix bots`.
pub async fn run(args: BotsArgs) -> Result<()> {
    let config = phoenix_config::Config::load().unwrap_or_default();
    let (store, _) = crate::exec::open_store(&config, false).await?;
    let repository = Arc::new(phoenix_bot::SurrealBotStore::new(Arc::new(store.clone())));
    let service = Arc::new(BotService::new(repository));
    match args.command {
        BotsSubcommand::List(args) => list(&service, args).await,
        BotsSubcommand::Show(args) => show(&service, args).await,
        BotsSubcommand::Health(args) => health(&service, args).await,
        BotsSubcommand::Capabilities(args) => capabilities(&service, args).await,
        BotsSubcommand::Performance(args) => performance(&service, args).await,
        BotsSubcommand::Inbox(args) => inbox(&service, args).await,
        BotsSubcommand::Routines(args) => routines(&service, args).await,
    }
}

async fn list(service: &BotService, args: crate::cli::BotsListArgs) -> Result<()> {
    let bots = service
        .list_bots(
            args.state.as_deref(),
            args.department.as_deref(),
            args.limit.unwrap_or(50),
        )
        .await
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    if args.json {
        let payload = json!({
            "bots": bots.iter().map(|bot| json!({
                "id": bot.id,
                "name": bot.name,
                "display_name": bot.display_name,
                "role": bot.role,
                "state": bot.state,
                "department": bot.department,
                "model": bot.model,
                "dispatchable": bot.dispatchable,
                "paused": bot.paused,
            })).collect::<Vec<_>>(),
            "count": bots.len(),
        });
        println!("{}", serde_json::to_string_pretty(&payload)?);
        return Ok(());
    }
    if bots.is_empty() {
        println!("(there are no bots)");
        return Ok(());
    }
    println!(
        "{:<28} {:<12} {:<12} {:<18} {:<10} {}",
        "NAME", "ROLE", "STATE", "DEPARTMENT", "MODEL", "ALIVE"
    );
    for bot in &bots {
        println!(
            "{:<28} {:<12} {:<12} {:<18} {:<10} {}",
            bot.name,
            bot.role,
            bot.state.as_str(),
            bot.department,
            bot.model.clone().unwrap_or_else(|| "inherit".into()),
            if bot.dispatchable { "yes" } else { "no" }
        );
    }
    println!("\n{} bot(s).", bots.len());
    Ok(())
}

async fn show(service: &BotService, args: crate::cli::BotsShowArgs) -> Result<()> {
    let bot = service
        .get_bot(&args.id)
        .await
        .map_err(|error| anyhow::anyhow!("{error}"))?
        .ok_or_else(|| anyhow::anyhow!("no bot named `{}`", args.id))?;
    if args.json {
        println!("{}", serde_json::to_string_pretty(&bot)?);
        return Ok(());
    }
    println!("name        {}", bot.name);
    println!("role        {}", bot.role);
    println!("department  {}", bot.department);
    println!("state       {}", bot.state.as_str());
    println!(
        "model       {}",
        bot.model.clone().unwrap_or_else(|| "inherit".into())
    );
    println!("scope       {}", bot.memory_scope());
    println!("dispatchable {}", bot.dispatchable);
    println!("capabilities {}", bot.capabilities.join(", "));
    println!("toolsets    {}", bot.toolsets.join(", "));
    println!("skills      {}", bot.skills.join(", "));
    if let Some(soul) = bot.soul.as_deref().filter(|soul| !soul.trim().is_empty()) {
        println!("\nsoul:\n{}", soul);
    }
    Ok(())
}

async fn health(service: &BotService, args: crate::cli::BotsHealthArgs) -> Result<()> {
    let overview = service
        .get_health_overview()
        .await
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    if args.json {
        println!("{}", serde_json::to_string_pretty(&overview)?);
        return Ok(());
    }
    let summary = &overview.summary;
    println!("total     {}", summary.total);
    println!("healthy   {}", summary.healthy);
    println!("stale     {}", summary.stale);
    println!("dead      {}", summary.dead);
    println!("sleeping  {}", summary.sleeping);
    println!("suspended {}", summary.suspended);
    println!("paused    {}", summary.paused);
    println!("archived  {}", summary.archived);
    println!("score     {:.2}", overview.fleet_health_score);
    println!("killswitch {}", overview.kill_switch);
    if !overview.bots.is_empty() {
        println!("\n{:<28} {:<12} {:<10} {}", "NAME", "LIVENESS", "RESPONDS", "LAST HEARTBEAT");
        for bot in &overview.bots {
            println!(
                "{:<28} {:<12} {:<10} {}",
                bot.bot_name,
                bot.liveness,
                if bot.is_responsive { "yes" } else { "no" },
                bot.last_heartbeat
                    .map(|value| value.to_rfc3339())
                    .unwrap_or_else(|| "never".into())
            );
        }
    }
    Ok(())
}

async fn capabilities(service: &BotService, args: crate::cli::BotsCapabilitiesArgs) -> Result<()> {
    let scope = service
        .get_capabilities(&args.id)
        .await
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    if args.json {
        println!("{}", serde_json::to_string_pretty(&scope)?);
        return Ok(());
    }
    println!("bot         {}", scope.bot);
    println!("model       {}", scope.declared.model.clone().unwrap_or_else(|| "inherit".into()));
    println!("memory      {}", scope.declared.memory_scope);
    println!("capabilities {}", scope.capabilities.join(", "));
    println!("toolsets    {}", scope.toolsets.join(", "));
    println!("skills      {}", scope.skills.join(", "));
    println!("mcp servers {}", scope.declared.mcp_servers.join(", "));
    if !scope.denied_capabilities.is_empty() {
        println!("denied      {}", scope.denied_capabilities.join(", "));
    }
    if !scope.demoted_capabilities.is_empty() {
        println!("demoted     {}", scope.demoted_capabilities.join(", "));
    }
    Ok(())
}

async fn performance(service: &BotService, args: crate::cli::BotsPerformanceArgs) -> Result<()> {
    let performance = service
        .get_performance(&args.id)
        .await
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    if args.json {
        println!("{}", serde_json::to_string_pretty(&performance)?);
        return Ok(());
    }
    println!("bot          {}", performance.bot_name);
    println!("reputation   {} ({})", performance.reputation_score, performance.reputation_tier);
    println!("success      {:.1}%", performance.success_rate_percent);
    println!("runs         {}", performance.total_runs);
    println!("basis        {}", performance.basis);
    println!("tokens       {} in, {} out", performance.usage.input_tokens, performance.usage.output_tokens);
    println!("cost         {} micro", performance.usage.cost_micros);
    Ok(())
}

async fn inbox(service: &BotService, args: crate::cli::BotsInboxArgs) -> Result<()> {
    let inbox = service
        .get_inbox(&args.id, !args.all, args.limit.unwrap_or(20))
        .await
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    if args.json {
        println!("{}", serde_json::to_string_pretty(&inbox)?);
        return Ok(());
    }
    println!("{} unread.", inbox.unread_count);
    if inbox.messages.is_empty() {
        println!("(the inbox is empty)");
        return Ok(());
    }
    for message in &inbox.messages {
        println!(
            "\n[{}] from {} ({})\n{}",
            message.status, message.from_bot, message.created_at.to_rfc3339(), message.content
        );
    }
    Ok(())
}

async fn routines(service: &BotService, args: crate::cli::BotsRoutinesArgs) -> Result<()> {
    let routines = service
        .list_routines(&args.id)
        .await
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    if args.json {
        println!("{}", serde_json::to_string_pretty(&routines)?);
        return Ok(());
    }
    if routines.is_empty() {
        println!("(this bot has no routines)");
        return Ok(());
    }
    for routine in &routines {
        println!(
            "{:<24} {:<20} {:<8} {}",
            routine.name,
            routine.cron_expression.clone().unwrap_or_default(),
            if routine.enabled { "on" } else { "off" },
            routine.description.clone().unwrap_or_default()
        );
    }
    Ok(())
}
