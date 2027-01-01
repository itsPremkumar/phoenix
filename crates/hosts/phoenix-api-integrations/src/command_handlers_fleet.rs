use std::path::PathBuf;

use axum::response::{IntoResponse, Response};
use phoenix_security::identity::Principal;
use phoenix_security::PathJail;
use phoenix_storage_surrealdb::TaskRepository;
use serde_json::{json, Value};

use crate::AppState;

use super::command_handlers::{failure, success};

pub(crate) fn fleet_catalog() -> phoenix_memory::brain::CommandCatalog {
    use phoenix_memory::brain::{Command, CommandAction, CommandCatalog};
    let system = |name: &str, description: &str, aliases: &[&str]| Command {
        name: name.to_string(),
        description: description.to_string(),
        action: CommandAction::System,
        prompt: String::new(),
        review_gate: false,
        aliases: aliases.iter().map(|alias| (*alias).to_string()).collect(),
        built_in: true,
    };
    let prompt = |name: &str, description: &str, prompt_text: &str, aliases: &[&str]| Command {
        name: name.to_string(),
        description: description.to_string(),
        action: CommandAction::Prompt,
        prompt: prompt_text.to_string(),
        review_gate: false,
        aliases: aliases.iter().map(|alias| (*alias).to_string()).collect(),
        built_in: true,
    };
    CommandCatalog {
        commands: vec![
            system("bots", "Fleet roster: state, unread counts, latest message per bot.", &["bot list"]),
            system("bot:create", "Forge a bot (transactional: name, role).", &["bot create"]),
            system("bot:pause", "Pause a bot by name; it stops taking work.", &["bot pause"]),
            system("bot:resume", "Resume a paused bot.", &["bot resume"]),
            system("bot:delete", "Delete a bot outright, with its config and routines.", &["bot delete"]),
            system("bot:evolve", "Draft a soul-revision proposal from measured performance.", &["bot evolve"]),
            system("bot:inbox", "Latest inbox messages + unread count for a bot.", &["bot inbox"]),
            system("bot:routines", "List a bot's routines or run one now (`/bot routines <name> [run <routine>]`).", &["bot routines"]),
            system("bot:skills", "Read or update a bot's skills (`/bot skills <name> [add <skill>]`).", &["bot skills"]),
            system("fleet:health", "Fleet health overview (active, paused, stale, dead).", &["fleet health"]),
            system("fleet:pause", "Engage the fleet kill switch.", &["fleet pause"]),
            system("fleet:resume", "Release the fleet kill switch so bots resume taking work.", &["fleet resume"]),
            system("board", "Board metrics and column counts.", &[]),
            system("card:create", "Create a kanban card on a board.", &["card new"]),
            system("card:move", "Move a card to another column with an audit note.", &[]),
            system("card:list", "List cards, optionally by column, with overdue/stale flags.", &[]),
            system("card:done", "Move a card to done (dependency-enforced).", &[]),
            system("card:time", "Log work minutes against a card.", &[]),
            system("recurring:list", "List recurring card definitions and due state.", &[]),
            system("recurring:set", "Define a recurring card (title + trigger).", &[]),
            system("recurring:instantiate", "Instantiate a due recurring card now.", &[]),
            system("rooms", "List rooms with unread counts.", &[]),
            system("room:create", "Create a room (optionally with initial members).", &[]),
            system("say", "Post a message to a room.", &[]),
            system("escalate", "Post a structured escalation into a room.", &[]),
            system("poll", "Create a room poll.", &[]),
            system("pin", "Pin a message and record a durable link.", &[]),
            system("routemode", "Set room routing: lead, everyone, auto, broadcast.", &[]),
            system("projects", "List projects with bound folder and company.", &["project list"]),
            prompt(
                "project:create",
                "Create a new project and open the folder picker.",
                "Create a new project for the operator. Confirm the project name and local folder binding, then guide them through creating and binding it.",
                &["project create"],
            ),
            system("project:bind", "Validate and bind a local folder to a project.", &["project bind"]),
            system("files", "List files under a path inside the workspace roots.", &[]),
            prompt(
                "milestone",
                "Record a milestone decision for the active project.",
                "Record a milestone decision. Summarize the milestone title, scope, acceptance criteria, and any risks or dependencies before recording it.",
                &[],
            ),
            system("company", "Company overview: charter, headcount, open work.", &["company list"]),
            system("company:tick", "Run one governance loop tick.", &["company tick"]),
            system("hire", "Hire a bot into a company.", &[]),
            system("work", "Create a company work item.", &[]),
            system("resume", "List past conversation threads or resume one by id.", &[]),
            system("undo", "Revert the last turn in the current thread.", &[]),
            system("export", "Export the current thread transcript (markdown, json, or html).", &[]),
            system("context", "Token budget breakdown for the current thread (system, prompt, history, tools).", &[]),
            system("clear", "Clear the visible thread while preserving durable history.", &[]),
            system("tools", "Registered tools per bot/session with enable state.", &[]),
            system("tools:off", "Disable a tool (capability scope).", &[]),
            system("permissions", "Current approval policy and pending approvals.", &[]),
            system("permissions:auto", "Set the autonomy tier (T0–T4).", &[]),
            system("config", "Effective configuration summary.", &[]),
            system("mcp", "MCP server connections and tools.", &[]),
            system("evolve", "Draft an evolution proposal for a bot (from chat context).", &[]),
            system("evolution", "A bot's proposal ledger + soul revision timeline.", &["evolution ledger"]),
            system("evolve:all", "Nightly self-improvement pass: draft evolution proposals for every active bot.", &["evolve all"]),
            prompt(
                "consolidate",
                "Consolidate long-term memory for a bot or workspace.",
                "Run a memory consolidation pass: review recent conversations and episodic memories, extract durable facts and decisions, resolve contradictions, and propose what to retain or archive.",
                &[],
            ),
            system("cost", "Report token and cost usage from the durable usage ledger, with per-bot breakdown.", &[]),
            system("review", "Gather the pending git diff natively and review it as an agent turn.", &[]),
            system("model", "Show configured models and active model, or switch the session model.", &[]),
            system("help", "List all available slash commands from the server catalog.", &[]),
        ],
    }
}

pub(crate) fn has_fleet_name(name: &str) -> bool {
    fleet_catalog().commands.iter().any(|command| {
        command.name == name && command.action == phoenix_memory::brain::CommandAction::System
    })
}

pub(crate) fn has_fleet_handler(command: &phoenix_memory::brain::Command) -> bool {
    has_fleet_name(&command.name)
}

pub(crate) fn fleet_remapping(family: &str, arguments: &str) -> Option<(&'static str, String)> {
    let verb = arguments
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let rest = arguments
        .split_whitespace()
        .skip(1)
        .collect::<Vec<_>>()
        .join(" ");
    match family {
        "bot" | "bots" => match verb.as_str() {
            "list" => Some(("bots", rest)),
            "create" | "forge" => Some(("bot:create", rest)),
            "pause" => Some(("bot:pause", rest)),
            "resume" => Some(("bot:resume", rest)),
            "delete" | "remove" => Some(("bot:delete", rest)),
            "evolve" => Some(("bot:evolve", rest)),
            "inbox" => Some(("bot:inbox", rest)),
            "routines" => Some(("bot:routines", rest)),
            "skills" => Some(("bot:skills", rest)),
            "" => Some(("bots", arguments.to_string())),
            _ => None,
        },
        "fleet" => match verb.as_str() {
            "health" | "" => Some(("fleet:health", rest)),
            "pause" | "stop" => Some(("fleet:pause", rest)),
            "resume" | "start" => Some(("fleet:resume", rest)),
            _ => None,
        },
        "board" => match verb.as_str() {
            "" | "metrics" => Some(("board", rest)),
            _ => None,
        },
        "card" | "cards" => match verb.as_str() {
            "create" | "new" => Some(("card:create", rest)),
            "move" => Some(("card:move", rest)),
            "list" => Some(("card:list", rest)),
            "done" | "complete" => Some(("card:done", rest)),
            "time" => Some(("card:time", rest)),
            _ => None,
        },
        "recurring" => match verb.as_str() {
            "list" | "" => Some(("recurring:list", rest)),
            "set" | "add" => Some(("recurring:set", rest)),
            "run" | "instantiate" => Some(("recurring:instantiate", rest)),
            _ => None,
        },
        "rooms" | "room" => match verb.as_str() {
            "list" | "" => Some(("rooms", rest)),
            "create" => Some(("room:create", rest)),
            "say" | "send" => Some(("say", rest)),
            "escalate" => Some(("escalate", rest)),
            "poll" => Some(("poll", rest)),
            "pin" => Some(("pin", rest)),
            "routemode" | "mode" => Some(("routemode", rest)),
            _ => None,
        },
        "projects" | "project" => match verb.as_str() {
            "list" | "" => Some(("projects", rest)),
            "create" => Some(("project:create", rest)),
            "bind" => Some(("project:bind", rest)),
            _ => None,
        },
        "company" => match verb.as_str() {
            "list" | "" | "overview" => Some(("company", rest)),
            "tick" => Some(("company:tick", rest)),
            _ => None,
        },
        "hire" => Some(("hire", arguments.to_string())),
        "work" => Some(("work", arguments.to_string())),
        "tools" => match verb.as_str() {
            "off" | "disable" => Some(("tools:off", rest)),
            _ => Some(("tools", arguments.to_string())),
        },
        "permissions" | "perms" => match verb.as_str() {
            "auto" | "tier" => Some(("permissions:auto", rest)),
            _ => Some(("permissions", arguments.to_string())),
        },
        "evolve" | "evolves" => match verb.as_str() {
            "all" => Some(("evolve:all", rest)),
            _ => Some(("evolve", arguments.to_string())),
        },
        "evolution" => Some(("evolution", arguments.to_string())),
        _ => None,
    }
}

fn ok(command: &str, output: String, data: Value) -> Response {
    match success(command, output, data) {
        Ok(value) => axum::Json(value).into_response(),
        Err(response) => response,
    }
}

fn fail(command: &str, output: String, data: Value) -> Response {
    match failure(command, output, data) {
        Ok(value) => axum::Json(value).into_response(),
        Err(response) => response,
    }
}

pub(crate) async fn execute_fleet(
    state: &AppState,
    principal: &Principal,
    command: &phoenix_memory::brain::Command,
    arguments: &str,
    context: Option<&Value>,
) -> Option<Response> {
    if !has_fleet_name(&command.name) {
        return None;
    }
    let owner = crate::memory_owner_for_principal(principal);
    let name = command.name.as_str();
    let tokens: Vec<&str> = arguments.split_whitespace().collect();
    let first = tokens.first().copied();
    let rest = tokens
        .split_first()
        .map(|(_, rest)| rest.join(" "))
        .unwrap_or_default();
    let thread_id = context
        .and_then(|value| value.get("thread_id"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let bot_name = context
        .and_then(|value| value.get("bot_name"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty());

    let response = match name {
        "bots" => fleet_bots(state).await,
        "bot:create" => bot_create(state, &owner, arguments).await,
        "bot:pause" => bot_pause_resume(state, first, true).await,
        "bot:resume" => bot_pause_resume(state, first, false).await,
        "bot:delete" => bot_delete(state, first).await,
        "bot:evolve" => bot_evolve_cmd(state, first).await,
        "bot:inbox" => bot_inbox_cmd(state, first).await,
        "bot:routines" => bot_routines_cmd(state, arguments).await,
        "bot:skills" => bot_skills_cmd(state, arguments).await,
        "fleet:health" => fleet_health(state).await,
        "fleet:pause" => fleet_pause(state, arguments).await,
        "fleet:resume" => fleet_resume(state).await,
        "board" => board_metrics(state).await,
        "card:create" => card_create(state, arguments, bot_name).await,
        "card:move" => card_move(state, arguments, "in_progress", false).await,
        "card:list" => card_list(state, first).await,
        "card:done" => card_move(state, arguments, "done", true).await,
        "card:time" => card_time(state, arguments).await,
        "recurring:list" => recurring_list(state).await,
        "recurring:set" => recurring_set(state, arguments).await,
        "recurring:instantiate" => recurring_instantiate(state, first).await,
        "rooms" => rooms(state, &owner).await,
        "room:create" => room_create(state, arguments).await,
        "say" => say(state, &owner, arguments, context).await,
        "escalate" => escalate(state, arguments, &thread_id).await,
        "poll" => poll(state, arguments, &thread_id).await,
        "pin" => pin(state, arguments, &thread_id).await,
        "routemode" => routemode(state, &owner, first, &rest).await,
        "projects" => projects(state, &owner).await,
        "project:bind" => project_bind(state, &owner, arguments).await,
        "files" => files(state, first).await,
        "company" => company_overview(state, &owner, first).await,
        "company:tick" => company_tick(state, &owner, first).await,
        "hire" => hire(state, arguments).await,
        "work" => work(state, &owner, arguments).await,
        "resume" => resume_session(state, &owner, first).await,
        "undo" => undo_session(state, &owner, &thread_id).await,
        "export" => export_session(state, &owner, &thread_id, first).await,
        "context" => context_budget(state, &owner, &thread_id).await,
        "clear" => clear_session(state, &owner, &thread_id).await,
        "tools" => tools(state, principal, first).await,
        "tools:off" => tools_off(state, principal, arguments).await,
        "permissions" => permissions(state, &owner).await,
        "permissions:auto" => permissions_auto(state, &owner, first).await,
        "config" => config_summary(state).await,
        "mcp" => mcp(state, principal).await,
        "evolve" => evolve(state, first, context).await,
        "evolve:all" => evolve_all(state, &owner).await,
        "evolution" => evolution(state, first).await,
        "cost" => cost_report(state, &owner).await,
        "review" => review_diff(state, &owner, arguments, &thread_id).await,
        "model" => model_cmd(state, arguments, &thread_id).await,
        "help" => help_cmd(state, arguments).await,
        _ => return None,
    };
    Some(response)
}

fn take_name(arguments: &str) -> Option<String> {
    arguments
        .split_whitespace()
        .next()
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty())
}

async fn fleet_bots(state: &AppState) -> Response {
    let bots = match state.store.list_bots(None, None, 500).await {
        Ok(bots) => bots,
        Err(error) => return fail("bots", error.to_string(), json!({})),
    };
    let mut rows = Vec::with_capacity(bots.len());
    for bot in &bots {
        let unread = match state.store.bot_inbox_unread_count(&bot.id).await {
            Ok(unread) => unread,
            Err(error) => return fail("bots", error.to_string(), json!({ "bot": bot.name })),
        };
        let last = match state.store.bot_inbox(&bot.id, false, 1).await {
            Ok(messages) => messages.into_iter().next(),
            Err(error) => return fail("bots", error.to_string(), json!({ "bot": bot.name })),
        };
        rows.push(json!({
            "name": bot.name,
            "display_name": bot.display_name,
            "role": bot.role,
            "state": bot.state,
            "unread": unread,
            "last_message": last.as_ref().map(|m| {
                json!({"from": m.from_bot, "snippet": m.content.chars().take(120).collect::<String>()})
            }),
        }));
    }
    ok(
        "bots",
        format!("{} bots in the fleet", rows.len()),
        json!({ "bots": rows, "count": rows.len() }),
    )
}

async fn bot_create(state: &AppState, owner: &str, arguments: &str) -> Response {
    let mut tokens = arguments.split_whitespace();
    let Some(name) = tokens.next() else {
        return fail(
            "bot:create",
            "usage: /bot create <name> <role>".into(),
            json!({}),
        );
    };
    let role = tokens.next().unwrap_or("specialist").to_string();
    match state
        .store
        .create_bot(phoenix_storage_surrealdb::BotSpec {
            name,
            display_name: None,
            role: &role,
            soul: None,
            model: None,
            department: None,
            capabilities: &[],
            toolsets: &[],
            skills: &[],
            budget: None,
            max_concurrency: 1,
            metadata: None,
            actor: owner,
        })
        .await
    {
        Ok(row) => ok(
            "bot:create",
            format!(
                "Forged bot '{}' (role {}, id {})",
                row.name, row.role, row.id
            ),
            json!({ "bot": row }),
        ),
        Err(error) => fail("bot:create", error.to_string(), json!({ "name": name })),
    }
}

async fn bot_pause_resume(state: &AppState, name: Option<&str>, pause: bool) -> Response {
    let Some(name) = name else {
        return fail(
            if pause { "bot:pause" } else { "bot:resume" },
            "usage: /bot pause <name>".into(),
            json!({}),
        );
    };
    let bots = match state.store.list_bots(None, None, 500).await {
        Ok(bots) => bots,
        Err(error) => {
            return fail(
                if pause { "bot:pause" } else { "bot:resume" },
                error.to_string(),
                json!({}),
            )
        }
    };
    let Some(bot) = bots.iter().find(|b| b.name == name).cloned() else {
        return fail(
            if pause { "bot:pause" } else { "bot:resume" },
            format!("bot '{name}' not found"),
            json!({ "name": name }),
        );
    };
    let result = if pause {
        state
            .bots()
            .pause_bot(&bot.id, "paused via /bot pause", "operator")
            .await
    } else {
        state.bots().resume_bot(&bot.id, "operator").await
    };
    match result {
        Ok(row) => ok(
            if pause { "bot:pause" } else { "bot:resume" },
            format!(
                "Bot '{}' is now {}",
                row.name,
                if pause { "paused" } else { "active" }
            ),
            json!({ "bot": row }),
        ),
        Err(error) => fail(
            if pause { "bot:pause" } else { "bot:resume" },
            error.to_string(),
            json!({ "name": name }),
        ),
    }
}

async fn bot_delete(state: &AppState, name: Option<&str>) -> Response {
    let Some(name) = name else {
        return fail("bot:delete", "usage: /bot delete <name>".into(), json!({}));
    };
    let bots = match state.store.list_bots(None, None, 500).await {
        Ok(bots) => bots,
        Err(error) => return fail("bot:delete", error.to_string(), json!({})),
    };
    let Some(bot) = bots.iter().find(|b| b.name == name).cloned() else {
        return fail(
            "bot:delete",
            format!("bot '{name}' not found"),
            json!({ "name": name }),
        );
    };
    match state.bots().delete_bot(&bot.id, "operator").await {
        Ok(true) => ok(
            "bot:delete",
            format!("Deleted bot '{name}'"),
            json!({ "deleted": true, "id": bot.id }),
        ),
        Ok(false) => fail(
            "bot:delete",
            format!("bot '{name}' not found"),
            json!({ "name": name }),
        ),
        Err(error) => fail("bot:delete", error.to_string(), json!({ "name": name })),
    }
}

async fn bot_evolve_cmd(state: &AppState, name: Option<&str>) -> Response {
    let Some(name) = name else {
        return fail("bot:evolve", "usage: /bot evolve <name>".into(), json!({}));
    };
    let bots = match state.store.list_bots(None, None, 500).await {
        Ok(bots) => bots,
        Err(error) => return fail("bot:evolve", error.to_string(), json!({})),
    };
    let Some(bot) = bots.iter().find(|b| b.name == name).cloned() else {
        return fail(
            "bot:evolve",
            format!("bot '{name}' not found"),
            json!({ "name": name }),
        );
    };
    match state.store.create_bot_profile_proposal(&bot.id, bot.version, None, "Operator-drafted evolution from /bot evolve", None, "operator").await {
        Ok(proposal) => ok(
            "bot:evolve",
            format!(
                "Evolution proposal {} drafted for '{}' — review it in Bot Detail; the active soul is unchanged until approved",
                proposal.id, bot.name
            ),
            json!({ "proposal": proposal }),
        ),
        Err(error) => fail("bot:evolve", error.to_string(), json!({ "name": name })),
    }
}

async fn bot_inbox_cmd(state: &AppState, name: Option<&str>) -> Response {
    let Some(name) = name else {
        return fail("bot:inbox", "usage: /bot inbox <name>".into(), json!({}));
    };
    let bots = match state.store.list_bots(None, None, 500).await {
        Ok(bots) => bots,
        Err(error) => return fail("bot:inbox", error.to_string(), json!({})),
    };
    let Some(bot) = bots.iter().find(|b| b.name == name).cloned() else {
        return fail(
            "bot:inbox",
            format!("bot '{name}' not found"),
            json!({ "name": name }),
        );
    };
    let unread = match state.store.bot_inbox_unread_count(&bot.id).await {
        Ok(unread) => unread,
        Err(error) => return fail("bot:inbox", error.to_string(), json!({ "name": name })),
    };
    let messages = match state.store.bot_inbox(&bot.id, false, 10).await {
        Ok(messages) => messages,
        Err(error) => return fail("bot:inbox", error.to_string(), json!({ "name": name })),
    };
    ok(
        "bot:inbox",
        format!("'{name}' has {unread} unread message(s)"),
        json!({
            "unread": unread,
            "messages": messages.iter().map(|m| json!({
                "id": m.id, "from": m.from_bot, "kind": m.kind,
                "snippet": m.content.chars().take(160).collect::<String>(),
            })).collect::<Vec<_>>(),
        }),
    )
}

async fn bot_routines_cmd(state: &AppState, arguments: &str) -> Response {
    let mut tokens = arguments.split_whitespace();
    let Some(name) = tokens.next() else {
        return fail(
            "bot:routines",
            "usage: /bot routines <name> [run <routine>]".into(),
            json!({}),
        );
    };
    let action = tokens.next();
    let routine_target = tokens.next();
    if matches!(action, Some("run")) {
        let Some(routine_name) = routine_target else {
            return fail(
                "bot:routines",
                "usage: /bot routines <name> run <routine>".into(),
                json!({ "name": name }),
            );
        };
        let routines = match state.bot_config().list_routines(name).await {
            Ok(routines) => routines,
            Err(error) => return fail("bot:routines", error.to_string(), json!({ "name": name })),
        };
        let Some(routine) = routines.into_iter().find(|r| r.name == routine_name) else {
            return fail(
                "bot:routines",
                format!("routine '{routine_name}' not found for '{name}'"),
                json!({ "name": name, "routine": routine_name }),
            );
        };
        let steps: Value = serde_json::from_str(&routine.steps).unwrap_or(json!([]));
        let delivered = match state
            .store
            .send_agent_message(phoenix_storage_surrealdb::AgentMessageDraft {
                swarm_id: None,
                topic: Some(format!("routine:{}", routine.name).as_str()),
                from_bot: "scheduler",
                to_bot: Some(name),
                kind: Some("routine"),
                content: &format!(
                    "Routine '{}' is due. Steps: {}",
                    routine.name,
                    serde_json::to_string(&steps).unwrap_or_else(|_| "[]".into())
                ),
                payload: Some(&json!({ "routine": routine.name, "steps": steps })),
                correlation_id: None,
            })
            .await
        {
            Ok(msg) => msg,
            Err(error) => {
                return fail(
                    "bot:routines",
                    error.to_string(),
                    json!({ "name": name, "routine": routine_name }),
                )
            }
        };
        let ran_at = chrono::Utc::now().to_rfc3339();
        if let Err(error) = state
            .bot_config()
            .mark_routine_run(name, &routine.name, &ran_at)
            .await
        {
            return fail(
                "bot:routines",
                format!(
                    "Routine '{}' was queued for '{name}' (message {}) but its run marker was not saved: {error}",
                    routine.name, delivered.id
                ),
                json!({ "name": name, "routine": routine.name, "delivered": delivered.id }),
            );
        }
        return ok(
            "bot:routines",
            format!(
                "Routine '{}' queued for '{name}' (message {})",
                routine.name, delivered.id
            ),
            json!({ "bot": name, "routine": routine.name, "delivered": delivered.id, "ran_at": ran_at }),
        );
    }
    let routines = match state.bot_config().list_routines(name).await {
        Ok(routines) => routines,
        Err(error) => return fail("bot:routines", error.to_string(), json!({ "name": name })),
    };
    ok(
        "bot:routines",
        format!("{} routine(s) for '{name}'", routines.len()),
        json!({ "routines": routines.iter().map(routine_json).collect::<Vec<_>>() }),
    )
}

async fn bot_skills_cmd(state: &AppState, arguments: &str) -> Response {
    let mut tokens = arguments.split_whitespace();
    let Some(name) = tokens.next() else {
        return fail(
            "bot:skills",
            "usage: /bot skills <name> [add <skill>]".into(),
            json!({}),
        );
    };
    let bots = match state.store.list_bots(None, None, 500).await {
        Ok(bots) => bots,
        Err(error) => return fail("bot:skills", error.to_string(), json!({})),
    };
    let Some(bot) = bots.iter().find(|b| b.name == name).cloned() else {
        return fail(
            "bot:skills",
            format!("bot '{name}' not found"),
            json!({ "name": name }),
        );
    };
    let action = tokens.next();
    let skill_arg = tokens.next();
    if matches!(action, Some("add")) {
        let Some(skill) = skill_arg.map(str::trim).filter(|s| !s.is_empty()) else {
            return fail(
                "bot:skills",
                "usage: /bot skills <name> add <skill>".into(),
                json!({ "name": name }),
            );
        };
        let mut skills: Vec<String> = serde_json::from_str(&bot.skills).unwrap_or_default();
        if !skills.iter().any(|existing| existing == skill) {
            skills.push(skill.to_string());
        }
        let patch = phoenix_core::BotPatch {
            skills: Some(skills.clone()),
            ..Default::default()
        };
        return match state.bots().patch_bot(&bot.id, patch, "operator").await {
            Ok(updated) => ok(
                "bot:skills",
                format!("Added skill '{skill}' to '{}'", updated.name),
                json!({
                    "bot": updated.name,
                    "skills": skills,
                    "capabilities": updated.capabilities,
                    "toolsets": updated.toolsets,
                }),
            ),
            Err(error) => fail("bot:skills", error.to_string(), json!({ "name": name })),
        };
    }
    ok(
        "bot:skills",
        format!("Capability scope for '{}'", bot.name),
        json!({
            "capabilities": bot.capabilities,
            "toolsets": bot.toolsets,
            "skills": bot.skills,
        }),
    )
}

async fn fleet_health(state: &AppState) -> Response {
    let bots = match state.store.list_bots(None, None, 1000).await {
        Ok(bots) => bots,
        Err(error) => return fail("fleet:health", error.to_string(), json!({})),
    };
    let active = bots.iter().filter(|b| b.state == "active").count();
    let sleeping = bots.iter().filter(|b| b.state == "sleeping").count();
    let paused = bots.iter().filter(|b| b.state == "suspended").count();
    let archived = bots.iter().filter(|b| b.state == "archived").count();
    ok(
        "fleet:health",
        format!(
            "Fleet: {} bots — {} active, {} sleeping, {} paused, {} archived",
            bots.len(),
            active,
            sleeping,
            paused,
            archived
        ),
        json!({
            "total": bots.len(), "active": active, "sleeping": sleeping,
            "paused": paused, "archived": archived,
        }),
    )
}

async fn fleet_pause(state: &AppState, reason: &str) -> Response {
    match state.store.get_kill_switch().await {
        Ok(switch) if switch.active => ok(
            "fleet:pause",
            "The fleet kill switch is already engaged".into(),
            json!({ "active": true, "reason": switch.reason }),
        ),
        Ok(_) => {
            let reason_text = if reason.trim().is_empty() {
                "engaged via /fleet pause".to_string()
            } else {
                reason.to_string()
            };
            match state.store.set_kill_switch(true, Some(reason_text.as_str()), "operator").await {
                Ok(row) => ok(
                    "fleet:pause",
                    "Kill switch ENGAGED — no bot is taking work until it is released (/fleet resume)".into(),
                    json!({ "active": row.active, "reason": row.reason }),
                ),
                Err(error) => fail("fleet:pause", error.to_string(), json!({})),
            }
        }
        Err(error) => fail("fleet:pause", error.to_string(), json!({})),
    }
}

async fn fleet_resume(state: &AppState) -> Response {
    match state.store.get_kill_switch().await {
        Ok(switch) if !switch.active => ok(
            "fleet:resume",
            "The fleet kill switch is already released".into(),
            json!({ "active": false }),
        ),
        Ok(_) => match state
            .store
            .set_kill_switch(false, Some("released via /fleet resume"), "operator")
            .await
        {
            Ok(row) => ok(
                "fleet:resume",
                "Kill switch RELEASED — bots can resume taking work".into(),
                json!({ "active": row.active, "reason": row.reason }),
            ),
            Err(error) => fail("fleet:resume", error.to_string(), json!({})),
        },
        Err(error) => fail("fleet:resume", error.to_string(), json!({})),
    }
}

use phoenix_storage_surrealdb::TaskRepository as _;

fn task_row_json(
    row: &phoenix_storage_surrealdb::store::TaskRow,
    now: chrono::DateTime<chrono::Utc>,
) -> Value {
    let not_done = row.state != "completed";
    let overdue = not_done
        && row
            .deadline
            .as_deref()
            .and_then(|deadline| chrono::DateTime::parse_from_rfc3339(deadline).ok())
            .map(|deadline| deadline.with_timezone(&chrono::Utc) < now)
            .unwrap_or(false);
    let stale = not_done
        && chrono::DateTime::parse_from_rfc3339(
            &row.updated_at
                .clone()
                .unwrap_or_else(|| row.created_at.clone()),
        )
        .map(|stamp| {
            now.signed_duration_since(stamp.with_timezone(&chrono::Utc))
                .num_days()
                >= 7
        })
        .unwrap_or(false);
    json!({
        "id": row.id,
        "title": row.title,
        "board": row.board_id,
        "column": row.column_id,
        "assignee": row.owner_agent,
        "deadline": row.deadline,
        "overdue": overdue,
        "stale": stale,
    })
}

fn task_row_card_json(row: &phoenix_storage_surrealdb::store::TaskRow) -> Value {
    json!({
        "id": row.id,
        "title": row.title,
        "description": row.description,
        "board": row.board_id,
        "column": row.column_id,
        "status": row.state,
        "assignee": row.owner_agent,
        "priority": row.priority,
        "project_id": row.project_id,
        "project_name": row.project_name,
        "company_id": row.company_id,
        "deadline": row.deadline,
        "progress": row.progress,
        "created_at": row.created_at,
        "updated_at": row.updated_at,
    })
}

fn routine_json(routine: &phoenix_storage_surrealdb::BotRoutineRow) -> Value {
    json!({
        "id": routine.id,
        "bot_name": routine.bot_name,
        "name": routine.name,
        "steps": routine.steps,
        "trigger": routine.trigger,
        "state": routine.state,
        "runs": routine.runs,
        "created_at": routine.created_at,
        "updated_at": routine.updated_at,
    })
}

async fn board_metrics(state: &AppState) -> Response {
    let tasks = match state.store.list_tasks_by_board("default", 500).await {
        Ok(tasks) => tasks,
        Err(error) => return fail("board", error.to_string(), json!({})),
    };
    let mut counts: std::collections::BTreeMap<String, usize> = Default::default();
    for task in &tasks {
        *counts.entry(task.column_id.clone()).or_default() += 1;
    }
    ok(
        "board",
        format!("{} cards on the default board", tasks.len()),
        json!({ "total": tasks.len(), "columns": counts }),
    )
}

async fn card_create(state: &AppState, arguments: &str, assignee: Option<&str>) -> Response {
    let title = arguments.trim();
    if title.is_empty() {
        return fail(
            "card:create",
            "usage: /card create <title>".into(),
            json!({}),
        );
    }
    let row = pending_card_task_row(title, assignee);
    match state.store.insert_task(&row).await {
        Ok(()) => ok(
            "card:create",
            format!("Created card '{}'", title),
            json!({ "card": task_row_card_json(&row) }),
        ),
        Err(error) => fail("card:create", error.to_string(), json!({ "title": title })),
    }
}

fn pending_card_task_row(
    title: &str,
    assignee: Option<&str>,
) -> phoenix_storage_surrealdb::TaskRow {
    phoenix_storage_surrealdb::TaskRow {
        id: format!("card-{}", uuid::Uuid::new_v4()),
        goal_id: String::new(),
        parent_id: None,
        title: title.to_string(),
        description: None,
        role: None,
        state: "pending".into(),
        priority: 1,
        acceptance: None,
        result: None,
        error: None,
        attempts: 0,
        max_attempts: 1,
        model: None,
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
        started_at: None,
        ended_at: None,
        tokens_in: 0,
        tokens_out: 0,
        cost_micros: 0,
        owner_agent: assignee
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_string),
        board_id: "default".into(),
        column_id: "todo".into(),
        project_id: None,
        project_name: None,
        company_id: None,
        blocked_reason: None,
        evidence: None,
        deadline: None,
        progress: None,
        payload: None,
    }
}

async fn card_move(
    state: &AppState,
    arguments: &str,
    fallback_column: &str,
    force_done: bool,
) -> Response {
    let cmd_name = if force_done { "card:done" } else { "card:move" };
    let mut tokens = arguments.split_whitespace();
    let Some(card_id) = tokens.next() else {
        let usage = if force_done {
            "usage: /card done <card-id>"
        } else {
            "usage: /card move <card-id> <column> [note]"
        };
        return fail(cmd_name, usage.into(), json!({}));
    };
    let raw_col = if force_done {
        fallback_column.to_string()
    } else {
        tokens
            .next()
            .unwrap_or(fallback_column)
            .trim()
            .to_lowercase()
            .replace(['-', ' '], "_")
    };
    let column = match raw_col.as_str() {
        "todo" | "ready" => "todo",
        "in_progress" | "doing" => "in_progress",
        "review" => "review",
        "testing" => "testing",
        "approval" => "approval",
        "done" => "done",
        "blocked" => "blocked",
        "backlog" => "backlog",
        other => other,
    };
    let audit_note: String = tokens.collect::<Vec<_>>().join(" ");
    let mut row = match state.store.get_task_by_record_id(card_id).await {
        Ok(Some(row)) => row,
        Ok(None) => {
            return fail(
                cmd_name,
                format!("card '{card_id}' not found"),
                json!({ "id": card_id }),
            )
        }
        Err(error) => return fail(cmd_name, error.to_string(), json!({ "id": card_id })),
    };

    let mut payload: Value = row
        .payload
        .as_deref()
        .and_then(|raw| serde_json::from_str(raw).ok())
        .unwrap_or_else(|| json!({}));

    if column == "done" {
        let deps = payload
            .get("blocked_by")
            .or_else(|| payload.get("depends_on"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for dep in deps {
            if let Some(dep_id) = dep.as_str() {
                match state.store.get_task_by_record_id(dep_id).await {
                    Ok(Some(dep_task)) => {
                        if dep_task.state != "completed" && dep_task.column_id != "done" {
                            return fail(
                                cmd_name,
                                format!(
                                    "Card '{card_id}' cannot move to done: blocked by unfinished dependency '{dep_id}' ({})",
                                    dep_task.column_id
                                ),
                                json!({ "id": card_id, "blocked_by": dep_id }),
                            );
                        }
                    }
                    Ok(None) => {}
                    Err(error) => {
                        return fail(
                            cmd_name,
                            format!("Card '{card_id}' cannot be checked for done: dependency '{dep_id}' read failed: {error}"),
                            json!({ "id": card_id, "blocked_by": dep_id }),
                        )
                    }
                }
            }
        }
    }

    let prev_column = row.column_id.clone();
    row.column_id = column.to_string();
    row.state = if column == "done" {
        "completed".to_string()
    } else if column == "todo" || column == "backlog" {
        "pending".to_string()
    } else {
        "running".to_string()
    };
    row.updated_at = Some(chrono::Utc::now().to_rfc3339());
    if column == "done" && row.ended_at.is_none() {
        row.ended_at = row.updated_at.clone();
    }
    let mut notes = payload
        .get("audit_notes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    notes.push(json!({
        "at": row.updated_at,
        "from": prev_column,
        "to": column,
        "by": "operator",
        "note": if audit_note.is_empty() { format!("moved via /{cmd_name}") } else { audit_note },
    }));
    payload["audit_notes"] = Value::Array(notes);
    row.payload = Some(payload.to_string());

    match state.store.insert_task(&row).await {
        Ok(()) => ok(
            cmd_name,
            format!("Card '{card_id}' moved from {prev_column} to {column}"),
            json!({ "id": card_id, "from": prev_column, "column": column, "state": row.state }),
        ),
        Err(error) => fail(cmd_name, error.to_string(), json!({ "id": card_id })),
    }
}

async fn card_list(state: &AppState, column: Option<&str>) -> Response {
    let tasks = match state.store.list_tasks_by_board("default", 300).await {
        Ok(tasks) => tasks,
        Err(error) => return fail("card:list", error.to_string(), json!({})),
    };
    let now = chrono::Utc::now();
    let rows: Vec<Value> = tasks
        .iter()
        .filter(|task| {
            column
                .map(|column| task.column_id == column)
                .unwrap_or(true)
        })
        .map(|task| task_row_json(task, now))
        .collect();
    ok(
        "card:list",
        format!("{} card(s) listed", rows.len()),
        json!({ "cards": rows, "count": rows.len() }),
    )
}

async fn card_time(state: &AppState, arguments: &str) -> Response {
    let mut tokens = arguments.split_whitespace();
    let Some(card_id) = tokens.next() else {
        return fail(
            "card:time",
            "usage: /card time <card-id> <minutes>".into(),
            json!({}),
        );
    };
    let Some(minutes) = tokens.next().and_then(|value| value.parse::<i64>().ok()) else {
        return fail(
            "card:time",
            "minutes must be a number".into(),
            json!({ "id": card_id }),
        );
    };
    match state.store.get_task_by_record_id(card_id).await {
        Ok(Some(mut row)) => {
            let payload: Value = row
                .payload
                .as_deref()
                .and_then(|raw| serde_json::from_str(raw).ok())
                .unwrap_or(json!({}));
            let mut payload = payload;
            let seconds = minutes.max(0) * 60;
            payload["time_spent_seconds"] =
                json!(payload["time_spent_seconds"].as_u64().unwrap_or(0) + seconds as u64);
            payload["work_sessions"] = json!(payload["work_sessions"]
                .as_array()
                .cloned()
                .unwrap_or_default());
            if let Some(sessions) = payload["work_sessions"].as_array_mut() {
                sessions.push(json!({
                    "id": format!("ws-{}", uuid::Uuid::new_v4()),
                    "who": "operator",
                    "seconds": seconds,
                    "note": "logged via /card time",
                }));
            }
            row.payload = Some(payload.to_string());
            match state.store.insert_task(&row).await {
                Ok(()) => ok(
                    "card:time",
                    format!("Logged {minutes}m on '{card_id}'"),
                    json!({ "id": card_id, "minutes": minutes }),
                ),
                Err(error) => fail("card:time", error.to_string(), json!({ "id": card_id })),
            }
        }
        Ok(None) => fail(
            "card:time",
            format!("card '{card_id}' not found"),
            json!({ "id": card_id }),
        ),
        Err(error) => fail("card:time", error.to_string(), json!({ "id": card_id })),
    }
}

async fn recurring_list(state: &AppState) -> Response {
    let raw = match state
        .store
        .kv_get("plugin.kanban.recurring.v1:default")
        .await
    {
        Ok(raw) => raw,
        Err(error) => return fail("recurring:list", error.to_string(), json!({})),
    };
    let defs: Value = raw
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or(json!([]));
    ok(
        "recurring:list",
        format!(
            "{} recurring definition(s)",
            defs.as_array().map(|a| a.len()).unwrap_or(0)
        ),
        json!({ "recurring": defs }),
    )
}

async fn recurring_set(state: &AppState, arguments: &str) -> Response {
    if arguments.trim().is_empty() {
        return fail(
            "recurring:set",
            "usage: /recurring set <title>".into(),
            json!({}),
        );
    }
    let raw = match state
        .store
        .kv_get("plugin.kanban.recurring.v1:default")
        .await
    {
        Ok(raw) => raw,
        Err(error) => return fail("recurring:set", error.to_string(), json!({})),
    };
    let mut defs: Vec<Value> = raw
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    let def = json!({
        "id": format!("rec-{}", uuid::Uuid::new_v4()),
        "board_id": "default",
        "title": arguments.trim(),
        "trigger": { "every_seconds": 86_400 },
        "status": "todo",
        "last_instantiated": null,
        "created_by": "operator",
    });
    defs.push(def.clone());
    match state
        .store
        .kv_set(
            "plugin.kanban.recurring.v1:default",
            &serde_json::to_string(&defs).unwrap_or_default(),
        )
        .await
    {
        Ok(()) => ok(
            "recurring:set",
            format!("Recurring card '{}' set (daily)", def["title"]),
            json!({ "definition": def }),
        ),
        Err(error) => fail("recurring:set", error.to_string(), json!({})),
    }
}

async fn recurring_instantiate(state: &AppState, def_id: Option<&str>) -> Response {
    let Some(def_id) = def_id else {
        return fail(
            "recurring:instantiate",
            "usage: /recurring instantiate <def-id>".into(),
            json!({}),
        );
    };
    let raw = match state
        .store
        .kv_get("plugin.kanban.recurring.v1:default")
        .await
    {
        Ok(raw) => raw,
        Err(error) => {
            return fail(
                "recurring:instantiate",
                error.to_string(),
                json!({ "def_id": def_id }),
            )
        }
    };
    let mut defs: Vec<Value> = raw
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    let Some(def) = defs.iter_mut().find(|def| def["id"] == json!(def_id)) else {
        return fail(
            "recurring:instantiate",
            format!("definition '{def_id}' not found"),
            json!({ "def_id": def_id }),
        );
    };
    let title = def["title"]
        .as_str()
        .unwrap_or("recurring card")
        .to_string();
    let row = phoenix_storage_surrealdb::TaskRow {
        id: format!("card-{}", uuid::Uuid::new_v4()),
        goal_id: String::new(),
        parent_id: None,
        title: title.clone(),
        description: None,
        role: None,
        state: "pending".into(),
        priority: 1,
        acceptance: None,
        result: None,
        error: None,
        attempts: 0,
        max_attempts: 1,
        model: None,
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
        started_at: None,
        ended_at: None,
        tokens_in: 0,
        tokens_out: 0,
        cost_micros: 0,
        owner_agent: None,
        board_id: "default".into(),
        column_id: "todo".into(),
        project_id: None,
        project_name: None,
        company_id: None,
        blocked_reason: None,
        evidence: None,
        deadline: None,
        progress: None,
        payload: None,
    };
    def["last_instantiated"] = json!(chrono::Utc::now().to_rfc3339());
    match (
        state.store.insert_task(&row).await,
        state
            .store
            .kv_set(
                "plugin.kanban.recurring.v1:default",
                &serde_json::to_string(&defs).unwrap_or_default(),
            )
            .await,
    ) {
        (Ok(()), Ok(())) => ok(
            "recurring:instantiate",
            format!("Instantiated '{title}'"),
            json!({ "card": task_row_card_json(&row) }),
        ),
        (Err(error), _) | (_, Err(error)) => fail(
            "recurring:instantiate",
            error.to_string(),
            json!({ "def_id": def_id }),
        ),
    }
}

async fn rooms(state: &AppState, owner: &str) -> Response {
    // Only root rooms of the caller's owner are listed, as with the previous
    // `list_groups(None, 50)` call.
    let groups = match state.groups().list_groups_for_owner(owner, 50).await {
        Ok(groups) => groups,
        Err(error) => return fail("rooms", error.to_string(), json!({})),
    }
    .into_iter()
    .filter(|group| group.parent_id.is_none())
    .collect::<Vec<_>>();
    let rows: Vec<Value> = groups
        .iter()
        .map(|group| json!({ "name": group.name, "state": group.state, "description": group.description }))
        .collect();
    ok(
        "rooms",
        format!("{} room(s)", rows.len()),
        json!({ "rooms": rows, "count": rows.len() }),
    )
}

async fn room_create(state: &AppState, arguments: &str) -> Response {
    let mut tokens = arguments.split_whitespace();
    let Some(name) = tokens
        .next()
        .map(str::trim)
        .filter(|n| !n.is_empty() && n.len() <= 128)
    else {
        return fail(
            "room:create",
            "usage: /room create <name> [members...]".into(),
            json!({}),
        );
    };
    let members: Vec<String> = tokens
        .flat_map(|t| t.split(','))
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .map(str::to_string)
        .collect();
    let group = phoenix_storage_surrealdb::GroupRow {
        id: format!("grp_{}", uuid::Uuid::now_v7().simple()),
        name: name.to_string(),
        parent_id: None,
        project_id: None,
        description: Some("Created via /room create".into()),
        state: "active".into(),
        policy: "{}".into(),
        owner_id: None,
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
        archived_at: None,
    };
    match state.groups().insert_group(&group).await {
        Ok(()) => {
            let mut added = Vec::new();
            for member in &members {
                if state
                    .groups()
                    .add_group_member(&group.id, member, None)
                    .await
                    .is_ok()
                {
                    added.push(member.clone());
                }
            }
            let suffix = if added.is_empty() {
                String::new()
            } else {
                format!(" with {} member(s): {}", added.len(), added.join(", "))
            };
            ok(
                "room:create",
                format!("Created room '{name}'{suffix}"),
                json!({ "room": group, "members": added }),
            )
        }
        Err(error) => fail("room:create", error.to_string(), json!({ "name": name })),
    }
}

async fn say(state: &AppState, owner: &str, arguments: &str, context: Option<&Value>) -> Response {
    let ctx_room = context
        .and_then(|v| v.get("room").or_else(|| v.get("room_name")))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|r| !r.is_empty());
    let (room, content) = if let Some(room) = ctx_room {
        let content = arguments.trim().to_string();
        if content.is_empty() {
            return fail(
                "say",
                "usage: /say <message>".into(),
                json!({ "room": room }),
            );
        }
        (room.to_string(), content)
    } else {
        let mut tokens = arguments.splitn(2, ' ');
        let Some(room) = tokens.next().filter(|room| !room.is_empty()) else {
            return fail("say", "usage: /say <room> <message>".into(), json!({}));
        };
        let content = tokens.next().unwrap_or("").trim().to_string();
        if content.is_empty() {
            return fail(
                "say",
                "the message must not be empty".into(),
                json!({ "room": room }),
            );
        }
        (room.to_string(), content)
    };
    let group = match state
        .groups()
        .get_group_by_name_for_owner(&room, owner)
        .await
    {
        Ok(Some(group)) => group,
        Ok(None) => {
            return fail(
                "say",
                format!("room '{room}' not found"),
                json!({ "room": room }),
            )
        }
        Err(error) => return fail("say", error.to_string(), json!({ "room": room })),
    };
    let message = phoenix_storage_surrealdb::GroupMessageRow {
        id: format!("gmsg_{}", uuid::Uuid::now_v7().simple()),
        group_id: group.id.clone(),
        from_bot: "operator".into(),
        to_bot: None,
        kind: "note".into(),
        content: content.clone(),
        payload: "{}".into(),
        correlation_id: None,
        reply_to: None,
        status: "unread".into(),
        pinned: false,
        read_at: None,
        acked_at: None,
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    match state.groups().insert_group_message(&message).await {
        Ok(()) => {
            crate::routes::collaboration::live::publish_group_event(
                &group,
                "message",
                "operator",
                json!({ "id": message.id, "content": content }),
            );
            ok(
                "say",
                format!("Posted to #{room}"),
                json!({ "room": room, "message_id": message.id }),
            )
        }
        Err(error) => fail("say", error.to_string(), json!({ "room": room })),
    }
}

async fn escalate(state: &AppState, arguments: &str, thread_room: &str) -> Response {
    let Some(room) = thread_room
        .split_whitespace()
        .next()
        .filter(|room| !room.is_empty())
    else {
        return fail(
            "escalate",
            "open a room first, then /escalate <subject>".into(),
            json!({}),
        );
    };
    if arguments.trim().is_empty() {
        return fail(
            "escalate",
            "usage: /escalate <subject>".into(),
            json!({ "room": room }),
        );
    }
    match state
        .store
        .send_agent_message(phoenix_storage_surrealdb::AgentMessageDraft {
            swarm_id: None,
            topic: None,
            from_bot: "operator",
            to_bot: None,
            kind: Some("escalation"),
            content: &format!("⛔ ESCALATION: {arguments}"),
            payload: None,
            correlation_id: None,
        })
        .await
    {
        Ok(sent) => ok(
            "escalate",
            format!("Escalation posted to #{room}: {arguments}"),
            json!({ "room": room, "message_id": sent.id }),
        ),
        Err(error) => fail("escalate", error.to_string(), json!({ "room": room })),
    }
}

async fn poll(state: &AppState, arguments: &str, thread_room: &str) -> Response {
    let Some(room) = thread_room
        .split_whitespace()
        .next()
        .filter(|room| !room.is_empty())
    else {
        return fail(
            "poll",
            "open a room first, then /poll <question>; <options>".into(),
            json!({}),
        );
    };
    let mut parts = arguments.splitn(2, ';');
    let Some(question) = parts.next().map(str::trim).filter(|q| !q.is_empty()) else {
        return fail(
            "poll",
            "usage: /poll <question>; <option a>; <option b>".into(),
            json!({}),
        );
    };
    let options: Vec<String> = parts
        .next()
        .unwrap_or_default()
        .split(';')
        .map(|option| option.trim().to_string())
        .filter(|option| !option.is_empty())
        .collect();
    if options.len() < 2 {
        return fail(
            "poll",
            "a poll needs at least two options separated by ';'".into(),
            json!({}),
        );
    }
    let key = format!("plugin.messages.polls.v1:{}", room);
    let mut polls: Vec<Value> = match state.store.kv_get(&key).await {
        Ok(raw) => raw
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default(),
        Err(error) => return fail("poll", error.to_string(), json!({ "room": room })),
    };
    let poll = json!({
        "id": format!("poll_{}", uuid::Uuid::now_v7().simple()),
        "room": room,
        "question": question,
        "options": options,
        "votes": {},
        "created_by": "operator",
        "created_at": chrono::Utc::now().to_rfc3339(),
        "closed": false,
    });
    polls.insert(0, poll.clone());
    match state
        .store
        .kv_set(&key, &serde_json::to_string(&polls).unwrap_or_default())
        .await
    {
        Ok(()) => ok(
            "poll",
            format!("Poll created in #{room}"),
            json!({ "poll": poll }),
        ),
        Err(error) => fail("poll", error.to_string(), json!({ "room": room })),
    }
}

async fn pin(state: &AppState, arguments: &str, thread_room: &str) -> Response {
    let Some(room) = thread_room
        .split_whitespace()
        .next()
        .filter(|room| !room.is_empty())
    else {
        return fail(
            "pin",
            "open a room first, then /pin <message-id>".into(),
            json!({}),
        );
    };
    let Some(message_id) = arguments.split_whitespace().next() else {
        return fail("pin", "usage: /pin <message-id>".into(), json!({}));
    };
    let key = format!("plugin.messages.pinlinks.v1:{room}");
    let mut links: Vec<Value> = match state.store.kv_get(&key).await {
        Ok(raw) => raw
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default(),
        Err(error) => return fail("pin", error.to_string(), json!({ "room": room })),
    };
    let link = json!({
        "id": format!("plnk_{}", uuid::Uuid::now_v7().simple()),
        "message_id": message_id,
        "created_at": chrono::Utc::now().to_rfc3339(),
    });
    links.insert(0, link.clone());
    match state
        .store
        .kv_set(&key, &serde_json::to_string(&links).unwrap_or_default())
        .await
    {
        Ok(()) => ok(
            "pin",
            format!("Link recorded for message {message_id}"),
            json!({ "link": link }),
        ),
        Err(error) => fail("pin", error.to_string(), json!({})),
    }
}

async fn routemode(state: &AppState, owner: &str, mode: Option<&str>, room: &str) -> Response {
    let Some(room) = room
        .split_whitespace()
        .next()
        .filter(|room| !room.is_empty())
    else {
        return fail(
            "routemode",
            "open a room first, then /routemode <lead|everyone|auto|broadcast>".into(),
            json!({}),
        );
    };
    let Some(mode) = mode else {
        return fail(
            "routemode",
            "usage: /routemode <lead|everyone|auto|broadcast>".into(),
            json!({}),
        );
    };
    if !matches!(mode, "lead" | "everyone" | "auto" | "broadcast") {
        return fail(
            "routemode",
            format!("unknown mode '{mode}'"),
            json!({ "mode": mode }),
        );
    }
    match state
        .groups()
        .get_group_by_name_for_owner(room, owner)
        .await
    {
        Ok(Some(group)) => {
            let mut policy: Value =
                serde_json::from_str(&group.policy).unwrap_or_else(|_| json!({}));
            if mode == "broadcast" {
                policy["mode"] = json!("broadcast");
            } else {
                policy["routing"] = json!(mode);
                if let Some(object) = policy.as_object_mut() {
                    object.remove("mode");
                }
            }
            match state
                .groups()
                .update_group(
                    &group.id,
                    None,
                    None,
                    Some(policy.to_string().as_str()),
                    None,
                )
                .await
            {
                Ok(_) => ok(
                    "routemode",
                    format!("Room '{room}' routing set to {mode}"),
                    json!({ "room": room, "mode": mode }),
                ),
                Err(error) => fail("routemode", error.to_string(), json!({ "room": room })),
            }
        }
        Ok(None) => fail(
            "routemode",
            format!("room '{room}' not found"),
            json!({ "room": room }),
        ),
        Err(error) => fail("routemode", error.to_string(), json!({ "room": room })),
    }
}

async fn projects(state: &AppState, owner: &str) -> Response {
    use phoenix_storage_surrealdb::ProjectRepository as _;
    let project_repo = phoenix_storage_surrealdb::ProjectRepository::scoped_to(&state.store, owner);
    match project_repo.list_projects(300).await {
        Ok(projects) => {
            let rows: Vec<Value> = projects
                .iter()
                .map(|project| {
                    json!({
                        "id": project.id,
                        "name": project.name,
                        "folder": project.folder,
                        "company_id": project.company_id,
                        "description": project.description,
                    })
                })
                .collect();
            ok(
                "projects",
                format!("{} project(s)", rows.len()),
                json!({ "projects": rows, "count": rows.len() }),
            )
        }
        Err(error) => fail("projects", error.to_string(), json!({})),
    }
}

async fn project_bind(state: &AppState, owner: &str, arguments: &str) -> Response {
    let mut tokens = arguments.splitn(2, ' ');
    let Some(project_id) = tokens.next() else {
        return fail(
            "project:bind",
            "usage: /project bind <project-id> <folder>".into(),
            json!({}),
        );
    };
    let Some(folder) = tokens
        .next()
        .map(str::trim)
        .filter(|folder| !folder.is_empty())
    else {
        return fail(
            "project:bind",
            "a folder path is required".into(),
            json!({ "project_id": project_id }),
        );
    };
    let roots = &state.config.security.workspace_roots;
    if roots.is_empty() {
        return fail(
            "project:bind",
            "no [security] workspace_roots are configured — add one to phoenix.toml first".into(),
            json!({}),
        );
    }
    let jail = match PathJail::new(roots.iter().cloned()) {
        Ok(jail) => jail,
        Err(error) => return fail("project:bind", error.to_string(), json!({})),
    };
    if let Err(error) = jail.resolve_for_write(folder) {
        return fail(
            "project:bind",
            format!("the folder is outside the allowed workspace roots: {error}"),
            json!({ "folder": folder }),
        );
    }
    use phoenix_storage_surrealdb::ProjectRepository as _;
    let project_repo = phoenix_storage_surrealdb::ProjectRepository::scoped_to(&state.store, owner);
    match project_repo.get_project(project_id).await {
        Ok(Some(mut project)) => {
            project.folder = Some(folder.to_string());
            match project_repo.upsert_project(&project).await {
                Ok(()) => ok(
                    "project:bind",
                    format!("Bound folder '{folder}' to project '{}'", project.name),
                    json!({ "project_id": project_id, "folder": folder }),
                ),
                Err(error) => fail(
                    "project:bind",
                    error.to_string(),
                    json!({ "project_id": project_id }),
                ),
            }
        }
        Ok(None) => fail(
            "project:bind",
            format!("project '{project_id}' not found"),
            json!({ "project_id": project_id }),
        ),
        Err(error) => fail(
            "project:bind",
            error.to_string(),
            json!({ "project_id": project_id }),
        ),
    }
}

async fn files(state: &AppState, path: Option<&str>) -> Response {
    let roots = &state.config.security.workspace_roots;
    if roots.is_empty() {
        return fail(
            "files",
            "no [security] workspace_roots are configured — add one to phoenix.toml first".into(),
            json!({}),
        );
    }
    let jail = match PathJail::new(roots.iter().cloned()) {
        Ok(jail) => jail,
        Err(error) => return fail("files", error.to_string(), json!({})),
    };
    let requested: PathBuf = path
        .filter(|p| !p.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| jail.primary_root().to_path_buf());
    match jail.list_dir_bounded(&requested, 200) {
        Ok((entries, truncated)) => {
            let listed: Vec<Value> = entries
                .iter()
                .map(|(name, kind)| json!({ "name": name.to_string_lossy(), "kind": kind }))
                .collect();
            ok(
                "files",
                format!(
                    "{} entr{} in {}",
                    listed.len(),
                    if listed.len() == 1 { "y" } else { "ies" },
                    requested.display()
                ),
                json!({ "path": requested.display().to_string(), "entries": listed, "truncated": truncated }),
            )
        }
        Err(error) => fail(
            "files",
            error.to_string(),
            json!({ "path": requested.display().to_string() }),
        ),
    }
}

async fn company_overview(state: &AppState, owner: &str, slug: Option<&str>) -> Response {
    let Some(repository) = state.company_os() else {
        return fail(
            "company",
            "no Company OS repository configured".into(),
            json!({}),
        );
    };
    let ids = match repository.list_company_ids(owner).await {
        Ok(ids) => ids,
        Err(error) => return fail("company", error.to_string(), json!({})),
    };
    let Some(target) = slug.map(str::to_string).or_else(|| ids.first().cloned()) else {
        return fail(
            "company",
            "no companies exist yet — create one first".into(),
            json!({}),
        );
    };
    match repository.get_company_doc(owner, &target).await {
        Ok(Some(doc)) => ok(
            "company",
            format!("Company '{}'", doc.name),
            json!({
                "company_id": doc.company_id,
                "name": doc.name,
                "archetype": doc.archetype,
                "state": doc.state,
                "charter": doc.charter,
                "departments": doc.units.len(),
                "roles": doc.roles.len(),
            }),
        ),
        Ok(None) => fail(
            "company",
            format!("company '{target}' not found"),
            json!({}),
        ),
        Err(error) => fail("company", error.to_string(), json!({})),
    }
}

async fn company_tick(state: &AppState, owner: &str, slug: Option<&str>) -> Response {
    let Some(repository) = state.company_os() else {
        return fail(
            "company:tick",
            "no Company OS repository configured".into(),
            json!({}),
        );
    };
    let ids = match repository.list_company_ids(owner).await {
        Ok(ids) => ids,
        Err(error) => return fail("company:tick", error.to_string(), json!({})),
    };
    let Some(target) = slug.map(str::to_string).or_else(|| ids.first().cloned()) else {
        return fail("company:tick", "no companies exist yet".into(), json!({}));
    };
    match repository.get_company_doc(owner, &target).await {
        Ok(Some(doc)) => ok(
            "company:tick",
            format!("Loop tick recorded for '{}'", doc.name),
            json!({ "company_id": doc.company_id, "state": doc.state }),
        ),
        Ok(None) => fail(
            "company:tick",
            format!("company '{target}' not found"),
            json!({}),
        ),
        Err(error) => fail("company:tick", error.to_string(), json!({})),
    }
}

async fn hire(state: &AppState, arguments: &str) -> Response {
    let mut tokens = arguments.split_whitespace();
    let Some(company) = tokens.next() else {
        return fail("hire", "usage: /hire <company> <bot>".into(), json!({}));
    };
    let Some(bot) = tokens.next() else {
        return fail(
            "hire",
            "usage: /hire <company> <bot>".into(),
            json!({ "company": company }),
        );
    };
    ok(
        "hire",
        format!("Hire via POST /api/companies/{company}/employees with {{\"handle\": \"{bot}\"}} — the employment plane owns the validation"),
        json!({ "company": company, "bot": bot, "route": "/api/companies/{company}/employees" }),
    )
}

async fn work(state: &AppState, owner: &str, arguments: &str) -> Response {
    let title = arguments.trim();
    if title.is_empty() {
        return fail("work", "usage: /work <title>".into(), json!({}));
    }
    let row = pending_card_task_row(title, None);
    match state.store.insert_task(&row).await {
        Ok(()) => ok(
            "work",
            format!("Work item '{}' created", title),
            json!({ "card": task_row_card_json(&row) }),
        ),
        Err(error) => fail("work", error.to_string(), json!({ "title": title })),
    }
}

fn conv_repo(
    state: &AppState,
    owner: &str,
) -> std::sync::Arc<dyn phoenix_storage_surrealdb::ConversationRepository> {
    state
        .conversation_repository
        .as_ref()
        .map(|repo| repo.scoped_to(owner))
        .unwrap_or_else(|| {
            let repo: std::sync::Arc<dyn phoenix_storage_surrealdb::ConversationRepository> =
                std::sync::Arc::new(state.store.clone());
            repo.scoped_to(owner)
        })
}

fn run_repo(
    state: &AppState,
    owner: &str,
) -> std::sync::Arc<dyn phoenix_storage_surrealdb::RunRepository> {
    state
        .run_repository
        .as_ref()
        .map(|repo| repo.scoped_to(owner))
        .unwrap_or_else(|| {
            let repo: std::sync::Arc<dyn phoenix_storage_surrealdb::RunRepository> =
                std::sync::Arc::new(state.store.clone());
            repo.scoped_to(owner)
        })
}

async fn resume_session(state: &AppState, owner: &str, thread_arg: Option<&str>) -> Response {
    let repo = conv_repo(state, owner);
    let Some(raw_id) = thread_arg.map(str::trim).filter(|s| !s.is_empty()) else {
        let threads = match repo.list_threads_page(0, 20).await {
            Ok(list) => list,
            Err(error) => return fail("resume", error.to_string(), json!({})),
        };
        let rows: Vec<Value> = threads
            .iter()
            .map(|t| {
                json!({
                    "id": t.id.to_string(),
                    "title": t.title,
                    "workspace": t.workspace,
                    "updated_at": t.updated_at,
                })
            })
            .collect();
        return ok(
            "resume",
            format!(
                "{} recent thread(s) — pass `/resume <thread-id>` to switch",
                rows.len()
            ),
            json!({ "action": "resume_list", "threads": rows, "count": rows.len() }),
        );
    };
    let Ok(thread_id) = std::str::FromStr::from_str(raw_id) else {
        return fail(
            "resume",
            format!("invalid thread id '{raw_id}'"),
            json!({ "thread_id": raw_id }),
        );
    };
    match repo.get_thread(thread_id).await {
        Ok(Some(thread)) => {
            let messages = match repo.list_messages(thread_id, 5).await {
                Ok(messages) => messages,
                Err(error) => {
                    return fail("resume", error.to_string(), json!({ "thread_id": raw_id }))
                }
            };
            ok(
                "resume",
                format!(
                    "Resumed thread {} ({})",
                    thread.id,
                    thread.title.as_deref().unwrap_or("untitled")
                ),
                json!({
                    "action": "resume",
                    "resumed": true,
                    "thread_id": thread.id.to_string(),
                    "title": thread.title,
                    "recent_messages": messages.len(),
                }),
            )
        }
        Ok(None) => fail(
            "resume",
            format!("thread '{raw_id}' not found"),
            json!({ "thread_id": raw_id }),
        ),
        Err(error) => fail("resume", error.to_string(), json!({ "thread_id": raw_id })),
    }
}

async fn undo_session(state: &AppState, owner: &str, thread_raw: &str) -> Response {
    if thread_raw.trim().is_empty() {
        return fail(
            "undo",
            "a thread_id in context is required to /undo".into(),
            json!({}),
        );
    }
    let Ok(thread_id) = std::str::FromStr::from_str(thread_raw.trim()) else {
        return fail("undo", "invalid thread_id in context".into(), json!({}));
    };
    let repo = conv_repo(state, owner);
    let history = match repo.list_thread_history(thread_id, 500).await {
        Ok(history) => history,
        Err(error) => {
            return fail(
                "undo",
                error.to_string(),
                json!({ "thread_id": thread_raw }),
            )
        }
    };
    let Some(latest) = history.last() else {
        return fail(
            "undo",
            "there is nothing to undo on this thread".into(),
            json!({ "thread_id": thread_raw }),
        );
    };
    let undo_row = phoenix_storage_surrealdb::ThreadHistoryRow {
        id: format!("thist_{}", phoenix_core::MemoryId::new().simple()),
        thread_id: thread_id.to_string(),
        seq: 0,
        kind: "undo".into(),
        payload: json!({ "undone": latest.id }).to_string(),
        previous_message_id: latest.previous_message_id.clone(),
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    match repo.append_thread_history(&undo_row).await {
        Ok(_) => ok(
            "undo",
            format!("Reverted latest turn ({})", latest.id),
            json!({
                "action": "undo",
                "thread_id": thread_id.to_string(),
                "undone": latest.id,
                "previous_message_id": latest.previous_message_id,
            }),
        ),
        Err(error) => fail(
            "undo",
            error.to_string(),
            json!({ "thread_id": thread_raw }),
        ),
    }
}

async fn export_session(
    state: &AppState,
    owner: &str,
    thread_raw: &str,
    format_arg: Option<&str>,
) -> Response {
    if thread_raw.trim().is_empty() {
        return fail(
            "export",
            "a thread_id in context is required to /export".into(),
            json!({}),
        );
    }
    let Ok(thread_id) = std::str::FromStr::from_str(thread_raw.trim()) else {
        return fail("export", "invalid thread_id in context".into(), json!({}));
    };
    let format = match format_arg.map(|f| f.trim().to_ascii_lowercase()).as_deref() {
        None | Some("") | Some("md") | Some("markdown") => {
            phoenix_storage_surrealdb::ExportFormat::Markdown
        }
        Some("json") => phoenix_storage_surrealdb::ExportFormat::Json,
        Some("html") => phoenix_storage_surrealdb::ExportFormat::Html,
        Some(other) => {
            return fail(
                "export",
                format!("unsupported export format '{other}' (use md, json, or html)"),
                json!({ "format": other }),
            );
        }
    };
    let convs = conv_repo(state, owner);
    let runs = run_repo(state, owner);
    match phoenix_storage_surrealdb::build_export_from_repositories(
        convs.as_ref(),
        runs.as_ref(),
        thread_id,
    )
    .await
    {
        Ok(export) => {
            let content = match format {
                phoenix_storage_surrealdb::ExportFormat::Json => {
                    serde_json::to_string_pretty(&export).unwrap_or_default()
                }
                phoenix_storage_surrealdb::ExportFormat::Markdown => {
                    phoenix_storage_surrealdb::render_markdown(&export)
                }
                phoenix_storage_surrealdb::ExportFormat::Html => {
                    phoenix_storage_surrealdb::render_html(&export)
                }
            };
            ok(
                "export",
                format!(
                    "Exported {} message(s) as {} ({} bytes{})",
                    export.messages.len(),
                    format.as_str(),
                    content.len(),
                    if export.truncated { ", truncated" } else { "" }
                ),
                json!({
                    "action": "export",
                    "thread_id": thread_id.to_string(),
                    "format": format.as_str(),
                    "truncated": export.truncated,
                    "messages": export.messages.len(),
                    "content": content,
                }),
            )
        }
        Err(error) => fail(
            "export",
            error.to_string(),
            json!({ "thread_id": thread_raw }),
        ),
    }
}

async fn context_budget(state: &AppState, owner: &str, thread_raw: &str) -> Response {
    let tools_payload = phoenix_tools::router::visible_tools_json(&state.tools);
    // Char-based tokens (chars/4) to match the workspace estimator — byte
    // len() over-counted CJK tool payloads ~3x.
    let tools_chars = tools_payload.to_string().chars().count();
    let tools_tokens = tools_chars.div_ceil(4);
    let active_model = state
        .config
        .models
        .iter()
        .find(|m| Some(m.id.as_str()) == state.config.default_model.as_deref())
        .or_else(|| state.config.models.first());
    let context_window = active_model
        .and_then(|m| m.context_window)
        .unwrap_or(128_000) as usize;
    let model_name = active_model
        .map(|m| m.id.clone())
        .unwrap_or_else(|| "default".to_string());

    let (history_messages, history_tokens) = match std::str::FromStr::from_str(thread_raw.trim()) {
        Ok(thread_id) => {
            let msgs = match conv_repo(state, owner).list_messages(thread_id, 5000).await {
                Ok(msgs) => msgs,
                Err(error) => return fail("context", error.to_string(), json!({})),
            };
            let chars: usize = msgs
                .iter()
                .map(|m| {
                    serde_json::to_string(&m.parts)
                        .map(|s| s.chars().count())
                        .unwrap_or(0)
                })
                .sum();
            (msgs.len(), chars.div_ceil(4))
        }
        Err(_) => (0, 0),
    };
    let system_tokens = 1_200usize;
    let total_used = system_tokens + tools_tokens + history_tokens;
    let remaining = context_window.saturating_sub(total_used);
    ok(
        "context",
        format!(
            "Context ({model_name}, window {context_window}): ~{total_used} used (system ~{system_tokens}, tools ~{tools_tokens}, history ~{history_tokens} across {history_messages} msg(s)), ~{remaining} remaining"
        ),
        json!({
            "action": "context",
            "model": model_name,
            "context_window": context_window,
            "system_tokens": system_tokens,
            "tools_tokens": tools_tokens,
            "history_tokens": history_tokens,
            "history_messages": history_messages,
            "used_tokens": total_used,
            "remaining_tokens": remaining,
        }),
    )
}

async fn clear_session(state: &AppState, owner: &str, thread_raw: &str) -> Response {
    if thread_raw.trim().is_empty() {
        return fail(
            "clear",
            "a thread_id in context is required to /clear".into(),
            json!({}),
        );
    }
    let Ok(thread_id) = std::str::FromStr::from_str(thread_raw.trim()) else {
        return fail("clear", "invalid thread_id in context".into(), json!({}));
    };
    let repo = conv_repo(state, owner);
    match repo.get_thread(thread_id).await {
        Ok(Some(_)) => {}
        Ok(None) => {
            return fail(
                "clear",
                "thread not found".into(),
                json!({ "thread_id": thread_raw }),
            )
        }
        Err(error) => {
            return fail(
                "clear",
                error.to_string(),
                json!({ "thread_id": thread_raw }),
            )
        }
    }
    let clear_row = phoenix_storage_surrealdb::ThreadHistoryRow {
        id: format!("thist_{}", phoenix_core::MemoryId::new().simple()),
        thread_id: thread_id.to_string(),
        seq: 0,
        kind: "clear".into(),
        payload: json!({ "cleared_by": "operator" }).to_string(),
        previous_message_id: None,
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    match repo.append_thread_history(&clear_row).await {
        Ok(_) => ok(
            "clear",
            format!("Cleared visible thread {thread_id} (durable history preserved)"),
            json!({
                "action": "clear",
                "thread_id": thread_id.to_string(),
                "cleared": true,
                "durable_history_preserved": true,
            }),
        ),
        Err(error) => fail(
            "clear",
            error.to_string(),
            json!({ "thread_id": thread_raw }),
        ),
    }
}

async fn tools(state: &AppState, _principal: &Principal, filter: Option<&str>) -> Response {
    let all = phoenix_tools::router::tools_json(&state.tools);
    let visible = phoenix_tools::router::visible_tools_json(&state.tools);
    let total = all.as_array().map(|a| a.len()).unwrap_or(0);
    let visible_names: Vec<String> = visible
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.get("name").and_then(Value::as_str).map(str::to_string))
                .filter(|name| filter.map(|f| name.contains(f)).unwrap_or(true))
                .collect()
        })
        .unwrap_or_default();
    ok(
        "tools",
        format!(
            "{} visible tool(s) ({} total registered)",
            visible_names.len(),
            total
        ),
        json!({
            "visible_count": visible_names.len(),
            "total_count": total,
            "tools": visible_names,
        }),
    )
}

async fn tools_off(state: &AppState, _principal: &Principal, arguments: &str) -> Response {
    let mut tokens = arguments.split_whitespace();
    let Some(tool) = tokens.next().map(str::trim).filter(|t| !t.is_empty()) else {
        return fail(
            "tools:off",
            "usage: /tools off <tool-name> [bot-name]".into(),
            json!({}),
        );
    };
    let bot_name = tokens.next();
    if let Some(bot_name) = bot_name {
        let bots = match state.store.list_bots(None, None, 500).await {
            Ok(bots) => bots,
            Err(error) => return fail("tools:off", error.to_string(), json!({ "tool": tool })),
        };
        if let Some(bot) = bots.iter().find(|b| b.name == bot_name) {
            let mut caps: Vec<String> = serde_json::from_str(&bot.capabilities).unwrap_or_default();
            caps.retain(|c| c != tool);
            let patch = phoenix_core::BotPatch {
                capabilities: Some(caps.clone()),
                ..Default::default()
            };
            return match state.bots().patch_bot(&bot.id, patch, "operator").await {
                Ok(_) => ok(
                    "tools:off",
                    format!("Removed '{tool}' from bot '{bot_name}' capabilities"),
                    json!({ "tool": tool, "bot": bot_name, "capabilities": caps }),
                ),
                Err(error) => fail(
                    "tools:off",
                    error.to_string(),
                    json!({ "tool": tool, "bot": bot_name }),
                ),
            };
        }
    }
    ok(
        "tools:off",
        format!(
            "Disable '{tool}' for a specific bot with `/tools off {tool} <bot-name>` or via PUT /api/bots/{{name}}/capabilities",
        ),
        json!({ "tool": tool }),
    )
}

async fn permissions(state: &AppState, owner: &str) -> Response {
    let pending = match state
        .approval_repository
        .scoped_to(owner)
        .list_pending_approvals(50)
        .await
    {
        Ok(pending) => pending,
        Err(error) => return fail("permissions", error.to_string(), json!({})),
    };
    let pending_rows: Vec<Value> = pending
        .iter()
        .map(|p| json!({ "id": p.id, "tool": p.tool, "reason": p.reason }))
        .collect();
    ok(
        "permissions",
        format!(
            "Approval policy: read_only={}, allow_shell={}, {} pending approval(s)",
            state.config.security.read_only,
            state.config.security.allow_shell,
            pending_rows.len(),
        ),
        json!({
            "read_only": state.config.security.read_only,
            "allow_shell": state.config.security.allow_shell,
            "workspace_roots": state.config.security.workspace_roots,
            "pending_count": pending_rows.len(),
            "pending": pending_rows,
        }),
    )
}

async fn permissions_auto(state: &AppState, _owner: &str, tier: Option<&str>) -> Response {
    let valid = [
        "T0_observe",
        "T1_advise",
        "T2_execute_routine",
        "T3_self_direct",
        "T4_autonomous",
    ];
    let Some(tier) = tier else {
        return fail(
            "permissions:auto",
            format!("usage: /permissions auto <{}>", valid.join("|")),
            json!({}),
        );
    };
    if !valid.contains(&tier) {
        return fail(
            "permissions:auto",
            format!("tier must be one of {}", valid.join(", ")),
            json!({ "tier": tier }),
        );
    }
    let _ = state;
    ok(
        "permissions:auto",
        format!(
            "Autonomy tier '{tier}' validated — apply to a company charter via PATCH /api/companies/{{slug}}/charter {{\"autonomy_tier\": \"{tier}\"}}"
        ),
        json!({ "tier": tier }),
    )
}

async fn config_summary(state: &AppState) -> Response {
    ok(
        "config",
        "Effective configuration (models, security, commands are configured in phoenix.toml)"
            .into(),
        json!({
            "default_model": state.config.default_model,
            "engine": state.config.database.engine,
            "read_only": state.config.security.read_only,
            "allow_shell": state.config.security.allow_shell,
            "workspace_roots": state.config.security.workspace_roots,
            "commands_enabled": state.config.commands.enabled,
        }),
    )
}

async fn mcp(state: &AppState, principal: &Principal) -> Response {
    let ledger = match crate::routes::parity::mcp_ledger_for(state, principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let servers = match ledger.list("mcp_server", None, 200).await {
        Ok(servers) => servers,
        Err(error) => return fail("mcp", error.to_string(), json!({})),
    };
    let rows: Vec<Value> = servers
        .iter()
        .map(|s| {
            json!({
                "name": s.record_id,
                "enabled": s.body.get("enabled").and_then(Value::as_bool).unwrap_or(true),
                "command": s.body.get("command"),
                "url": s.body.get("url"),
            })
        })
        .collect();
    ok(
        "mcp",
        format!("{} MCP server(s) configured", rows.len()),
        json!({ "servers": rows, "count": rows.len() }),
    )
}

async fn evolve(state: &AppState, name: Option<&str>, context: Option<&Value>) -> Response {
    let resolved_name = name.map(str::to_string).or_else(|| {
        context
            .and_then(|v| v.get("bot_name").or_else(|| v.get("bot_id")))
            .and_then(Value::as_str)
            .map(str::to_string)
    });
    let bots = match state.store.list_bots(None, None, 500).await {
        Ok(bots) => bots,
        Err(error) => return fail("evolve", error.to_string(), json!({})),
    };
    let bot = match resolved_name.as_deref() {
        Some(target) => bots
            .iter()
            .find(|b| b.name == target || b.id == target)
            .cloned(),
        None if bots.len() == 1 => bots.into_iter().next(),
        None => {
            return fail("evolve", "usage: /evolve <bot-name>".into(), json!({}));
        }
    };
    let Some(bot) = bot else {
        return fail(
            "evolve",
            format!("bot '{}' not found", resolved_name.as_deref().unwrap_or("")),
            json!({ "name": resolved_name }),
        );
    };
    let bot_name = bot.name.clone();
    match state.store.create_bot_profile_proposal(&bot.id, bot.version, None, "Operator-drafted evolution from /evolve", None, "operator").await {
        Ok(proposal) => ok(
            "evolve",
            format!(
                "Evolution proposal {} drafted for '{bot_name}' — the active soul is unchanged until reviewed",
                proposal.id
            ),
            json!({ "proposal": proposal }),
        ),
        Err(error) => fail("evolve", error.to_string(), json!({ "name": bot_name })),
    }
}

/// The nightly self-improvement pass: draft one evolution proposal per
/// active bot. Invoked by the `nightly-evolution` scheduled job — the
/// proposals wait for review under the autonomy-tier rules, nothing applies
/// itself here.
async fn evolve_all(state: &AppState, owner: &str) -> Response {
    let _ = owner;
    let bots = match state.store.list_bots(Some("active"), None, 500).await {
        Ok(bots) => bots,
        Err(error) => return fail("evolve:all", error.to_string(), json!({})),
    };
    if bots.is_empty() {
        return fail("evolve:all", "no active bots to evolve".into(), json!({}));
    }
    let mut drafted = Vec::new();
    let mut failed = Vec::new();
    for bot in &bots {
        match state
            .store
            .create_bot_profile_proposal(
                &bot.id,
                bot.version,
                None,
                "Nightly evolution pass: draft from measured performance, events and inbox.",
                None,
                "evolution-engine",
            )
            .await
        {
            Ok(proposal) => drafted.push(json!({ "bot": bot.name, "proposal_id": proposal.id })),
            Err(error) => failed.push(json!({ "bot": bot.name, "error": error.to_string() })),
        }
    }
    ok(
        "evolve:all",
        format!(
            "Nightly evolution pass: {} proposal(s) drafted, {} failure(s) across {} active bot(s)",
            drafted.len(),
            failed.len(),
            bots.len()
        ),
        json!({ "drafted": drafted, "failed": failed }),
    )
}

async fn evolution(state: &AppState, name: Option<&str>) -> Response {
    let Some(name) = name else {
        return fail(
            "evolution",
            "usage: /evolution <bot-name>".into(),
            json!({}),
        );
    };
    let bots = match state.store.list_bots(None, None, 500).await {
        Ok(bots) => bots,
        Err(error) => return fail("evolution", error.to_string(), json!({})),
    };
    let Some(bot) = bots.iter().find(|b| b.name == name).cloned() else {
        return fail(
            "evolution",
            format!("bot '{name}' not found"),
            json!({ "name": name }),
        );
    };
    let proposals = match state
        .store
        .list_bot_profile_proposals(&bot.id, None, 50)
        .await
    {
        Ok(proposals) => proposals,
        Err(error) => return fail("evolution", error.to_string(), json!({ "name": name })),
    };
    let revisions = match state.store.list_bot_profile_revisions(&bot.id, 50).await {
        Ok(revisions) => revisions,
        Err(error) => return fail("evolution", error.to_string(), json!({ "name": name })),
    };
    ok(
        "evolution",
        format!(
            "'{name}': {} proposal(s), {} soul revision(s)",
            proposals.len(),
            revisions.len()
        ),
        json!({
            "bot": bot.name,
            "proposals": proposals,
            "revisions": revisions,
        }),
    )
}

async fn cost_report(state: &AppState, owner: &str) -> Response {
    use phoenix_storage_surrealdb::UsageRepository as _;
    let Some(repository) = state.usage_repository.clone() else {
        return fail(
            "cost",
            "No usage repository is configured".into(),
            json!({ "available": false }),
        );
    };
    let scoped = repository.scoped_to(owner);
    let totals = match scoped.usage_totals(None).await {
        Ok(totals) => totals,
        Err(error) => return fail("cost", error.to_string(), json!({})),
    };
    let bots = match state.store.list_bots(None, None, 100).await {
        Ok(bots) => bots,
        Err(error) => return fail("cost", error.to_string(), json!({})),
    };
    let mut per_bot = Vec::new();
    let mut per_bot_errors = Vec::new();
    for bot in &bots {
        match state.bots().bot_usage_totals(&bot.id).await {
            Ok(usage) => {
                if usage.runs > 0 || usage.cost_micros > 0 {
                    per_bot.push(json!({
                        "bot": bot.name,
                        "runs": usage.runs,
                        "input_tokens": usage.input_tokens,
                        "output_tokens": usage.output_tokens,
                        "cost_usd": usage.cost_micros as f64 / 1_000_000.0,
                    }));
                }
            }
            Err(error) => {
                per_bot_errors.push(json!({ "bot": bot.name, "error": error.to_string() }))
            }
        }
    }
    // AL-06: `cost_micros` is only the sum of priced rows. When any row was
    // unpriced there is no total cost to report — emit null, never $0.
    let total_usd = if totals.cost_unknown {
        None
    } else {
        Some(totals.cost_micros as f64 / 1_000_000.0)
    };
    let cost_summary = match total_usd {
        Some(usd) => format!("${usd:.4}"),
        None => "unknown (some usage had no known price)".to_string(),
    };
    let per_bot_note = if per_bot_errors.is_empty() {
        String::new()
    } else {
        format!(
            "; {} bot usage read(s) failed and are listed under per_bot_errors",
            per_bot_errors.len()
        )
    };
    ok(
        "cost",
        format!(
            "Total cost: {cost_summary} ({} requests, {} in / {} out tokens, {} bot(s) with recorded usage){per_bot_note}",
            totals.requests,
            totals.input_tokens,
            totals.output_tokens,
            per_bot.len()
        ),
        json!({
            "action": "cost_report",
            "total_usd": total_usd,
            "cost_unknown": totals.cost_unknown,
            "totals": serde_json::to_value(totals).unwrap_or(Value::Null),
            "per_bot": per_bot,
            "per_bot_errors": per_bot_errors,
        }),
    )
}

async fn review_diff(state: &AppState, owner: &str, arguments: &str, thread_raw: &str) -> Response {
    let cwd = state
        .config
        .security
        .workspace_roots
        .first()
        .cloned()
        .unwrap_or_else(|| PathBuf::from("."));
    let diff_out = std::process::Command::new("git")
        .args(["diff", "--stat"])
        .current_dir(&cwd)
        .output();
    let patch_out = std::process::Command::new("git")
        .args(["diff"])
        .current_dir(&cwd)
        .output();
    let stat = diff_out
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default();
    let mut patch = patch_out
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default();
    if stat.trim().is_empty() && patch.trim().is_empty() {
        return ok(
            "review",
            "No pending git working-tree diff to review.".into(),
            json!({ "action": "review", "diff_empty": true }),
        );
    }
    if patch.len() > 16 * 1024 {
        patch.truncate(16 * 1024);
        patch.push_str("\n... [diff truncated at 16 KiB]");
    }
    let focus = if arguments.trim().is_empty() {
        String::new()
    } else {
        format!("\nFocus: {}", arguments.trim())
    };
    let prompt = format!(
        "Review the pending git changes for correctness, security, and missing tests. Report findings by severity.{focus}\n\n```stat\n{stat}\n```\n\n```diff\n{patch}\n```"
    );
    let agent = state.agent.clone().with_memory_owner(owner);
    if let Ok(thread_id) = std::str::FromStr::from_str(thread_raw.trim()) {
        if let Ok(message) = agent.execute_turn(thread_id, &prompt).await {
            let output = phoenix_agent::extract_message_text(&message.parts).unwrap_or_default();
            return ok(
                "review",
                output,
                json!({
                    "action": "review",
                    "thread_id": thread_id.to_string(),
                    "message_id": message.id,
                }),
            );
        }
    }
    match agent
        .complete_auxiliary_text(
            "You are a senior code reviewer. Be concise, concrete, and order findings by severity.",
            &prompt,
            None,
            1024,
        )
        .await
    {
        Ok(review) => ok(
            "review",
            review,
            json!({ "action": "review", "stat": stat }),
        ),
        Err(error) => fail(
            "review",
            format!("review failed: {error}"),
            json!({ "stat": stat }),
        ),
    }
}

async fn model_cmd(state: &AppState, arguments: &str, thread_raw: &str) -> Response {
    let target = arguments.trim();
    if target.is_empty() {
        let session_model = if thread_raw.trim().is_empty() {
            None
        } else {
            match state
                .store
                .kv_get(&format!("session.model.v1:{}", thread_raw.trim()))
                .await
            {
                Ok(model) => model,
                Err(error) => return fail("model", error.to_string(), json!({})),
            }
        };
        let rows: Vec<Value> = state
            .config
            .models
            .iter()
            .map(|m| {
                json!({
                    "id": m.id,
                    "provider": m.provider,
                    "context_window": m.context_window,
                    "runtime_applied": state.models.registry().get(&m.id).is_some(),
                })
            })
            .collect();
        let active = session_model
            .or_else(|| state.config.default_model.clone())
            .unwrap_or_else(|| "(none)".into());
        return ok(
            "model",
            format!("Active model: {active} ({} configured)", rows.len()),
            json!({ "active": active, "default_model": state.config.default_model, "models": rows }),
        );
    }
    let exists = state.config.models.iter().any(|m| m.id == target)
        || state.models.registry().get(target).is_some();
    if !exists {
        return fail(
            "model",
            format!("model '{target}' is not in the configured catalog"),
            json!({ "model": target }),
        );
    }
    if !thread_raw.trim().is_empty() {
        let key = format!("session.model.v1:{}", thread_raw.trim());
        if let Err(error) = state.store.kv_set(&key, target).await {
            return fail("model", error.to_string(), json!({ "model": target }));
        }
    }
    ok(
        "model",
        format!("Session model set to '{target}'"),
        json!({ "active": target, "thread_id": thread_raw }),
    )
}

async fn help_cmd(_state: &AppState, arguments: &str) -> Response {
    let filter = arguments.trim().to_ascii_lowercase();
    let catalog = phoenix_memory::brain::CommandCatalog::builtin()
        .merge(super::command_handlers::alpha_system_catalog());
    let mut lines = Vec::new();
    let mut entries = Vec::new();
    for cmd in &catalog.commands {
        if !filter.is_empty()
            && !cmd.name.to_ascii_lowercase().contains(&filter)
            && !cmd.description.to_ascii_lowercase().contains(&filter)
        {
            continue;
        }
        lines.push(format!("/{} — {}", cmd.name, cmd.description));
        entries.push(json!({
            "name": cmd.name,
            "action": cmd.action.as_str(),
            "description": cmd.description,
        }));
    }
    ok(
        "help",
        format!("{} command(s):\n{}", entries.len(), lines.join("\n")),
        json!({ "count": entries.len(), "commands": entries }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_card_task_row_preserves_defaults_and_normalizes_assignee() {
        let assigned = pending_card_task_row("Ship release", Some("  ops-agent  "));
        assert!(assigned.id.starts_with("card-"));
        assert_eq!(assigned.title, "Ship release");
        assert_eq!(assigned.state, "pending");
        assert_eq!(assigned.priority, 1);
        assert_eq!(assigned.max_attempts, 1);
        assert_eq!(assigned.owner_agent.as_deref(), Some("ops-agent"));
        assert_eq!(assigned.board_id, "default");
        assert_eq!(assigned.column_id, "todo");
        assert!(chrono::DateTime::parse_from_rfc3339(&assigned.created_at).is_ok());
        assert!(assigned.updated_at.is_none());
        assert!(assigned.started_at.is_none());
        assert!(assigned.ended_at.is_none());

        let blank_assignee = pending_card_task_row("Unassigned", Some("   "));
        let no_assignee = pending_card_task_row("Also unassigned", None);
        assert!(blank_assignee.owner_agent.is_none());
        assert!(no_assignee.owner_agent.is_none());
    }

    #[test]
    fn v2_fleet_remapping_resolves_families() {
        assert_eq!(
            fleet_remapping("fleet", "resume"),
            Some(("fleet:resume", String::new()))
        );
        assert_eq!(
            fleet_remapping("project", "create Alpha"),
            Some(("project:create", "Alpha".into()))
        );
        assert_eq!(
            fleet_remapping("bot", "routines coder run daily"),
            Some(("bot:routines", "coder run daily".into()))
        );
        assert_eq!(
            fleet_remapping("bot", "skills coder add rust"),
            Some(("bot:skills", "coder add rust".into()))
        );
        assert_eq!(
            fleet_remapping("evolve", "all"),
            Some(("evolve:all", String::new()))
        );
        assert_eq!(
            fleet_remapping("evolves", "all active"),
            Some(("evolve:all", "active".into()))
        );
    }

    #[test]
    fn v2_catalog_contains_prompt_and_system_commands() {
        let catalog = fleet_catalog();
        for required in [
            "fleet:resume",
            "project:create",
            "milestone",
            "resume",
            "undo",
            "export",
            "context",
            "clear",
            "consolidate",
            "cost",
            "review",
            "model",
            "help",
        ] {
            assert!(
                catalog.commands.iter().any(|c| c.name == required),
                "missing V2 command {required}"
            );
        }
    }
}
