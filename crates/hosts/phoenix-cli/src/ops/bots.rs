use anyhow::Result;
use phoenix_bot::BotService;
use serde_json::json;
use std::sync::Arc;

use crate::cli::{BotsArgs, BotsSubcommand};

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
        println!(
            "\n{:<28} {:<12} {:<10} {}",
            "NAME", "LIVENESS", "RESPONDS", "LAST HEARTBEAT"
        );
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
    println!(
        "model       {}",
        scope
            .declared
            .model
            .clone()
            .unwrap_or_else(|| "inherit".into())
    );
    println!("memory      {}", scope.declared.memory_scope);
    println!("capabilities {}", scope.capabilities.join(", "));
    println!("toolsets    {}", scope.toolsets.join(", "));
    println!("skills      {}", scope.skills.join(", "));
    println!("mcp servers {}", scope.declared.mcp_servers.join(", "));
    if let Some(denied) = scope
        .denied_capabilities
        .filter(|denied| !denied.is_empty())
    {
        println!("denied      {}", denied.join(", "));
    }
    if let Some(demoted) = scope
        .demoted_capabilities
        .filter(|demoted| !demoted.is_empty())
    {
        println!("demoted     {}", demoted.join(", "));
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
    println!(
        "reputation   {} ({})",
        performance
            .reputation_score
            .map(|score| score.to_string())
            .unwrap_or_else(|| "not measured".into()),
        performance.reputation_tier
    );
    println!(
        "success      {}",
        performance
            .success_rate_percent
            .map(|rate| format!("{rate:.1}%"))
            .unwrap_or_else(|| "not measured".into())
    );
    println!("runs         {}", performance.total_runs);
    println!("basis        {}", performance.basis);
    println!(
        "tokens       {} in, {} out",
        performance.usage.input_tokens, performance.usage.output_tokens
    );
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
            message.status,
            message.from_bot,
            message.created_at.to_rfc3339(),
            message.content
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
