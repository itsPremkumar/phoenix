//! `phoenix kanban` — work the operator-facing board over goals and tasks.
//!
//! The board is not a second database: a card *is* a task row, and a column is a lifecycle
//! state. The operator may move cards between the states the domain lets an operator own
//! (`pending`, `ready`, `blocked`); the worker-owned states still require the scheduler and
//! its lease, so this command never fabricates a completion.

use anyhow::{bail, Result};
use phoenix_config::Config;
use phoenix_core::{GoalId, GoalState, TaskId, TaskState};
use phoenix_storage_surrealdb::{GoalRow, Store, TaskRow};
use serde_json::{json, Value};

use crate::cli::{
    KanbanAddArgs, KanbanArgs, KanbanAssignArgs, KanbanGoalArgs, KanbanListArgs, KanbanMoveArgs,
    KanbanShowArgs, KanbanSubcommand,
};

/// The order columns are printed in. Unknown states are appended after these.
const COLUMNS: &[&str] = &[
    "pending",
    "ready",
    "blocked",
    "running",
    "verifying",
    "waiting_dependency",
    "retrying",
    "completed",
    "failed",
    "cancelled",
    "skipped",
];

/// Run `phoenix kanban`.
pub async fn run(args: KanbanArgs) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let (store, _) = crate::exec::open_store(&config, false).await?;
    match args.command {
        KanbanSubcommand::List(args) => list(&store, args).await,
        KanbanSubcommand::Add(args) => add(&store, args).await,
        KanbanSubcommand::Move(args) => move_card(&store, args).await,
        KanbanSubcommand::Assign(args) => assign(&store, args).await,
        KanbanSubcommand::Show(args) => show(&store, args).await,
        KanbanSubcommand::Goal(args) => goal(&store, args).await,
    }
}

async fn list(store: &Store, args: KanbanListArgs) -> Result<()> {
    let tasks = match args.goal.as_deref() {
        Some(goal) => store.list_tasks_by_goal(parse_goal(goal)?).await?,
        None => store.list_tasks(args.limit).await?,
    };
    let tasks = match args.state.as_deref() {
        Some(state) => {
            let state = parse_state(state)?;
            tasks
                .into_iter()
                .filter(|task| task.state == state.as_str())
                .collect::<Vec<_>>()
        }
        None => tasks,
    };
    if args.json {
        let payload: Vec<Value> = tasks.iter().map(task_json).collect();
        println!("{}", serde_json::to_string_pretty(&payload)?);
        return Ok(());
    }
    if tasks.is_empty() {
        println!("(the kanban is empty)");
        return Ok(());
    }
    let mut printed = false;
    for column in COLUMNS {
        let cards: Vec<&TaskRow> = tasks.iter().filter(|task| task.state == *column).collect();
        if cards.is_empty() {
            continue;
        }
        if printed {
            println!();
        }
        printed = true;
        println!("== {column} ({}) ==", cards.len());
        for task in cards {
            match &task.owner_agent {
                Some(owner) => println!("  {}  {}  [{}]", task.id, task.title, owner),
                None => println!("  {}  {}", task.id, task.title),
            }
        }
    }
    // A persisted state the enum does not know is shown rather than hidden.
    let unknown: Vec<&TaskRow> = tasks
        .iter()
        .filter(|task| !COLUMNS.contains(&task.state.as_str()))
        .collect();
    if !unknown.is_empty() {
        println!("\n== unknown ==");
        for task in unknown {
            println!("  {}  {}  [{}]", task.id, task.title, task.state);
        }
    }
    Ok(())
}

async fn add(store: &Store, args: KanbanAddArgs) -> Result<()> {
    let title = args.title.trim();
    if title.is_empty() {
        bail!("a card needs a title");
    }
    let state = parse_state(&args.state)?;
    require_operator_state(state)?;
    let goal_id = match (args.goal.as_deref(), args.goal_title.as_deref()) {
        (Some(raw), None) => {
            let id = parse_goal(raw)?;
            if store.get_goal(id).await?.is_none() {
                bail!("goal `{raw}` was not found");
            }
            id
        }
        (None, Some(goal_title)) => {
            let goal_title = goal_title.trim();
            if goal_title.is_empty() {
                bail!("`--goal-title` must not be empty");
            }
            let id = GoalId::new();
            store
                .insert_goal(&GoalRow {
                    id: id.to_string(),
                    title: goal_title.to_string(),
                    description: None,
                    state: GoalState::Active.as_str().into(),
                    plan: None,
                    created_at: chrono::Utc::now().to_rfc3339(),
                    updated_at: None,
                    completed_at: None,
                    budget: None,
                    result: None,
                })
                .await?;
            id
        }
        (Some(_), Some(_)) => bail!("use `--goal` or `--goal-title`, not both"),
        (None, None) => bail!("a card needs `--goal` or `--goal-title`"),
    };
    let id = TaskId::new();
    let max_attempts = args.max_attempts.clamp(1, 10);
    store
        .insert_task(&TaskRow {
            id: id.to_string(),
            goal_id: goal_id.to_string(),
            parent_id: None,
            title: title.to_string(),
            description: args.description,
            role: args.role,
            state: state.as_str().into(),
            priority: args.priority,
            acceptance: args.acceptance,
            result: None,
            error: None,
            attempts: 0,
            max_attempts,
            model: None,
            created_at: chrono::Utc::now().to_rfc3339(),
            updated_at: None,
            started_at: None,
            ended_at: None,
            tokens_in: 0,
            tokens_out: 0,
            cost_micros: 0,
            owner_agent: None,
            ..Default::default()
        })
        .await?;
    if let Some(owner) = args
        .owner
        .as_deref()
        .map(str::trim)
        .filter(|o| !o.is_empty())
    {
        store.assign_task_owner(id, Some(owner)).await?;
    }
    if args.json {
        let task = store
            .get_task(id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("the card disappeared after insertion"))?;
        println!("{}", serde_json::to_string_pretty(&task_json(&task))?);
    } else {
        println!("added {} to goal {} ({})", id, goal_id, state.as_str());
    }
    Ok(())
}

async fn move_card(store: &Store, args: KanbanMoveArgs) -> Result<()> {
    let id = parse_task(&args.task)?;
    let state = parse_state(&args.state)?;
    require_operator_state(state)?;
    store.update_task_state(id, state).await?;
    let task = store
        .get_task(id)
        .await?
        .ok_or_else(|| anyhow::anyhow!("task `{}` was not found", args.task))?;
    if args.json {
        println!("{}", serde_json::to_string_pretty(&task_json(&task))?);
    } else {
        println!("moved {} to {}", id, task.state);
    }
    Ok(())
}

async fn assign(store: &Store, args: KanbanAssignArgs) -> Result<()> {
    let id = parse_task(&args.task)?;
    if args.clear {
        if args.owner.is_some() {
            bail!("use `--owner` or `--clear`, not both");
        }
    } else if args
        .owner
        .as_deref()
        .map(str::trim)
        .filter(|owner| !owner.is_empty())
        .is_none()
    {
        bail!("an assignment needs `--owner` or `--clear`");
    }
    let owner = if args.clear {
        None
    } else {
        args.owner.as_deref().map(str::trim)
    };
    if !store.assign_task_owner(id, owner).await? {
        bail!("task `{}` was not found", args.task);
    }
    if args.json {
        let task = store
            .get_task(id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("task `{}` was not found", args.task))?;
        println!("{}", serde_json::to_string_pretty(&task_json(&task))?);
    } else {
        match owner {
            Some(owner) => println!("assigned {} to {}", id, owner),
            None => println!("cleared the owner of {}", id),
        }
    }
    Ok(())
}

async fn show(store: &Store, args: KanbanShowArgs) -> Result<()> {
    let id = parse_task(&args.task)?;
    let task = store
        .get_task(id)
        .await?
        .ok_or_else(|| anyhow::anyhow!("task `{}` was not found", args.task))?;
    if args.json {
        println!("{}", serde_json::to_string_pretty(&task_json(&task))?);
        return Ok(());
    }
    println!("{}", task.title);
    println!("id: {}", task.id);
    println!("goal: {}", task.goal_id);
    println!("state: {}", task.state);
    println!("priority: {}", task.priority);
    if let Some(owner) = &task.owner_agent {
        println!("owner: {owner}");
    }
    if let Some(role) = &task.role {
        println!("role: {role}");
    }
    if let Some(acceptance) = &task.acceptance {
        println!("acceptance: {acceptance}");
    }
    if let Some(description) = &task.description {
        println!("\n{description}");
    }
    if let Some(result) = &task.result {
        println!("\nresult:\n{result}");
    }
    if let Some(error) = &task.error {
        println!("\nerror:\n{error}");
    }
    Ok(())
}

async fn goal(store: &Store, args: KanbanGoalArgs) -> Result<()> {
    let title = args.title.trim();
    if title.is_empty() {
        bail!("a goal needs a title");
    }
    let id = GoalId::new();
    store
        .insert_goal(&GoalRow {
            id: id.to_string(),
            title: title.to_string(),
            description: args.description,
            state: GoalState::Active.as_str().into(),
            plan: None,
            created_at: chrono::Utc::now().to_rfc3339(),
            updated_at: None,
            completed_at: None,
            budget: None,
            result: None,
        })
        .await?;
    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({"id": id.to_string(), "title": title}))?
        );
    } else {
        println!("created goal {id}");
    }
    Ok(())
}

fn parse_task(raw: &str) -> Result<TaskId> {
    raw.parse::<TaskId>()
        .map_err(|_| anyhow::anyhow!("`{raw}` is not a task id"))
}

fn parse_goal(raw: &str) -> Result<GoalId> {
    raw.parse::<GoalId>()
        .map_err(|_| anyhow::anyhow!("`{raw}` is not a goal id"))
}

fn parse_state(raw: &str) -> Result<TaskState> {
    TaskState::parse(raw.trim()).ok_or_else(|| anyhow::anyhow!("`{raw}` is not a task state"))
}

/// The scheduler owns the execution states. An operator move may only choose a state the
/// domain allows from the current one; the store validates the transition itself.
fn require_operator_state(state: TaskState) -> Result<()> {
    match state {
        TaskState::Pending | TaskState::Ready | TaskState::Blocked => Ok(()),
        other => bail!(
            "`{}` is scheduler-owned; an operator may move a card to pending, ready or blocked",
            other.as_str()
        ),
    }
}

fn task_json(task: &TaskRow) -> Value {
    json!({
        "id": task.id,
        "goal_id": task.goal_id,
        "parent_id": task.parent_id,
        "title": task.title,
        "description": task.description,
        "role": task.role,
        "state": task.state,
        "priority": task.priority,
        "acceptance": task.acceptance,
        "result": task.result,
        "error": task.error,
        "attempts": task.attempts,
        "max_attempts": task.max_attempts,
        "owner": task.owner_agent,
        "created_at": task.created_at,
        "updated_at": task.updated_at,
    })
}
