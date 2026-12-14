use std::collections::{BTreeMap, BTreeSet};

use phoenix_core::{BotState, Budget, BudgetSnapshot, SwarmState};
use surrealdb::types::{Datetime, RecordId, SurrealValue};

use crate::engine::{value, Param, StatementSource};
use crate::repositories::common::record_key_from_id;
use crate::{
    GoalRecord, SurrealError, SurrealResult, SwarmBudget, TaskGoalBudgetState, TaskRecord,
};

const MAX_BUDGET_RUNS: usize = 10_000;

/// Immutable identity of a run record used as a collection key.
fn run_identity(id: &RecordId) -> String {
    format!("{}:{}", id.table.as_str(), record_key_from_id(id))
}

#[derive(SurrealValue)]
struct IdRow {
    id: RecordId,
}

#[derive(SurrealValue)]
struct Count {
    total: i64,
}

#[derive(SurrealValue)]
struct KillSwitch {
    active: bool,
}

#[derive(SurrealValue)]
struct Bot {
    id: RecordId,
    name: String,
    state: String,
    max_concurrency: i64,
    paused_at: Option<Datetime>,
    paused_reason: Option<String>,
}

#[derive(Clone, SurrealValue)]
struct Swarm {
    id: RecordId,
    record_id: String,
    owner_id: String,
    goal_id: Option<RecordId>,
    state: String,
    max_concurrency: i64,
    budget: Option<String>,
    started_at: Option<Datetime>,
}

#[derive(SurrealValue)]
struct BudgetRun {
    id: RecordId,
    owner_id: String,
    parent_run_id: Option<RecordId>,
    tokens_in: i64,
    tokens_out: i64,
    cost_micros: i64,
    steps: i64,
    started_at: Datetime,
}

#[derive(SurrealValue)]
struct TaskRouteLink {
    task: RecordId,
    resolved: bool,
    taken: Option<bool>,
}

#[derive(SurrealValue)]
struct TaskDependencyLink {
    task: RecordId,
    dependency: RecordId,
}

#[derive(SurrealValue)]
struct TaskSwarmLink {
    task: RecordId,
    swarm: RecordId,
}

#[derive(SurrealValue)]
struct BotSwarmLink {
    bot: RecordId,
    swarm: RecordId,
}

#[derive(SurrealValue)]
struct BotRunningCount {
    assigned_bot: RecordId,
    total: i64,
}

#[derive(SurrealValue)]
struct SwarmMemberCount {
    swarm: RecordId,
    bot: RecordId,
    total: i64,
}

#[derive(SurrealValue)]
struct SwarmRunningCount {
    swarm: RecordId,
    total: i64,
}

/// Everything `check_many` reads once for the whole candidate set, plus the
/// per-goal and per-swarm budget walks memoized lazily during evaluation.
///
/// Lazy memoization keeps error ordering identical to the per-candidate path:
/// a corrupt budget still fails only when its candidate is reached. The walks
/// are safe to share because within one transaction body no running task
/// changes before the first successful claim (the loop returns immediately
/// after it), so a second candidate reading the same goal or swarm would see
/// exactly the rows the first read saw.
struct DispatchPrefetch {
    kill_active: bool,
    goals: Vec<GoalRecord>,
    dependency_links: Vec<TaskDependencyLink>,
    dependencies: Vec<TaskRecord>,
    routes: Vec<TaskRouteLink>,
    bots: Vec<Bot>,
    bot_running: Vec<BotRunningCount>,
    swarm_links: Vec<TaskSwarmLink>,
    swarms: Vec<Swarm>,
    swarm_members: Vec<SwarmMemberCount>,
    swarm_running: Vec<SwarmRunningCount>,
    swarm_attempts: Vec<SwarmRunningCount>,
    bot_swarm_links: Vec<BotSwarmLink>,
    fallback_swarms: Vec<Swarm>,
    goal_budgets: BTreeMap<String, Option<TaskGoalBudgetState>>,
    swarm_snapshots: BTreeMap<String, BudgetSnapshot>,
}

pub async fn query<T: SurrealValue>(
    transaction: &mut impl StatementSource,
    statement: &str,
    parameters: Vec<Param>,
) -> SurrealResult<Vec<T>> {
    let mut query = transaction.statement(statement);
    for (name, parameter) in parameters {
        query = query.bind((name, parameter));
    }
    query
        .await
        .map_err(|error| SurrealError::Query(format!("dispatch query failed: {error}")))?
        .check()
        .map_err(|error| SurrealError::Query(format!("dispatch statement failed: {error}")))?
        .take(0)
        .map_err(|error| SurrealError::Query(format!("invalid dispatch result: {error}")))
}

fn checked_usage(current: u64, incoming: i64) -> SurrealResult<u64> {
    let incoming = u64::try_from(incoming)
        .map_err(|_| SurrealError::Record("persisted execution usage is negative".into()))?;
    current
        .checked_add(incoming)
        .ok_or_else(|| SurrealError::Record("persisted execution usage overflowed".into()))
}

pub async fn budget_snapshot(
    transaction: &mut impl StatementSource,
    owner: &str,
    tasks: Vec<RecordId>,
    started: Option<Datetime>,
) -> SurrealResult<BudgetSnapshot> {
    let roots: Vec<IdRow> = query(
        transaction,
        "SELECT out AS id FROM task_run WHERE owner_id = $owner AND in IN $tasks LIMIT 10001;",
        vec![("owner", value(owner)), ("tasks", value(tasks))],
    )
    .await?;
    if roots.len() > MAX_BUDGET_RUNS {
        return Err(SurrealError::Record(
            "goal/swarm run budget exceeds the 10000-run accounting bound".into(),
        ));
    }
    let mut pending: Vec<RecordId> = roots.into_iter().map(|row| row.id).collect();
    let mut seen = BTreeSet::new();
    let mut runs: BTreeMap<String, BudgetRun> = BTreeMap::new();
    while !pending.is_empty() {
        let unique: Vec<RecordId> = pending
            .drain(..)
            .filter(|id| seen.insert(run_identity(id)))
            .collect();
        if unique.is_empty() {
            break;
        }
        if runs.len() + unique.len() > MAX_BUDGET_RUNS {
            return Err(SurrealError::Record(
                "goal/swarm run budget exceeds the 10000-run accounting bound".into(),
            ));
        }
        let ids = unique;
        let rows: Vec<BudgetRun> = query(transaction,
            "SELECT id, owner_id, parent_run_id, tokens_in, tokens_out, cost_micros, steps, started_at FROM $runs;",
            vec![("runs", value(ids.clone()))],
        ).await?;
        if rows.len() != ids.len() || rows.iter().any(|run| run.owner_id != owner) {
            return Err(SurrealError::Record(
                "budget run link is missing or belongs to another owner".into(),
            ));
        }
        for row in rows {
            runs.insert(run_identity(&row.id), row);
        }
        let children: Vec<IdRow> = query(
            transaction,
            "SELECT id FROM run WHERE parent_run_id IN $parents AND owner_id = $owner LIMIT 10001;",
            vec![("parents", value(ids)), ("owner", value(owner))],
        )
        .await?;
        if children.len() > MAX_BUDGET_RUNS {
            return Err(SurrealError::Record(
                "goal/swarm run budget exceeds the 10000-run accounting bound".into(),
            ));
        }
        pending.extend(children.into_iter().map(|row| row.id));
    }
    let mut completed = BTreeSet::new();
    for id in runs.keys() {
        let mut chain = BTreeSet::new();
        let mut next = Some(id.clone());
        while let Some(id) = next {
            if completed.contains(&id) || !runs.contains_key(&id) {
                break;
            }
            if !chain.insert(id.clone()) {
                return Err(SurrealError::Record(
                    "persisted budget run ancestry contains a cycle".into(),
                ));
            }
            next = runs[&id].parent_run_id.as_ref().map(run_identity);
        }
        completed.extend(chain);
    }
    let mut snapshot = BudgetSnapshot {
        input_tokens: 0,
        output_tokens: 0,
        cost_micros: 0,
        // Ancestor run counters carry no in-flight cost reservation or
        // indeterminate marker.
        reserved_cost_micros: 0,
        cost_indeterminate: false,
        steps: 0,
        tool_calls: 0,
        elapsed_ms: 0,
    };
    let mut first_started = started;
    for run in runs.values() {
        if run
            .parent_run_id
            .as_ref()
            .is_none_or(|parent| !runs.contains_key(&run_identity(parent)))
        {
            snapshot.input_tokens = checked_usage(snapshot.input_tokens, run.tokens_in)?;
            snapshot.output_tokens = checked_usage(snapshot.output_tokens, run.tokens_out)?;
            snapshot.cost_micros = checked_usage(snapshot.cost_micros, run.cost_micros)?;
            snapshot.steps = checked_usage(snapshot.steps, run.steps)?;
        }
        if first_started
            .as_ref()
            .is_none_or(|first| run.started_at < *first)
        {
            first_started = Some(run.started_at);
        }
    }
    snapshot
        .input_tokens
        .checked_add(snapshot.output_tokens)
        .ok_or_else(|| SurrealError::Record("persisted total token usage overflowed".into()))?;
    let ids: Vec<RecordId> = runs.values().map(|run| run.id.clone()).collect();
    if !ids.is_empty() {
        let count: Vec<Count> = query(transaction,
            "SELECT count() AS total FROM run_event WHERE owner_id = $owner AND run_id IN $runs AND kind = 'tool.requested' GROUP ALL;",
            vec![("owner", value(owner)), ("runs", value(ids))],
        ).await?;
        snapshot.tool_calls = checked_usage(0, count.first().map_or(0, |row| row.total))?;
    }
    if let Some(started) = first_started {
        snapshot.elapsed_ms = chrono::Utc::now()
            .signed_duration_since(chrono::DateTime::<chrono::Utc>::from(started))
            .num_milliseconds()
            .max(0) as u64;
    }
    Ok(snapshot)
}

fn validate_budget(raw: &str, swarm: bool) -> SurrealResult<()> {
    let parsed: serde_json::Value = serde_json::from_str(raw)
        .map_err(|error| SurrealError::Record(format!("invalid persisted budget: {error}")))?;
    let fields = parsed
        .as_object()
        .ok_or_else(|| SurrealError::Record("persisted budget must be an object".into()))?;
    for field in fields.keys() {
        if !matches!(
            field.as_str(),
            "max_input_tokens"
                | "max_output_tokens"
                | "max_total_tokens"
                | "max_cost_micros"
                | "max_steps"
                | "max_tool_calls"
                | "max_wall_clock_secs"
        ) && !(swarm && field == "max_tasks")
        {
            return Err(SurrealError::Record(format!(
                "unknown persisted budget field `{field}`"
            )));
        }
    }
    Ok(())
}

fn budget_blockers(label: &str, budget: Budget, used: BudgetSnapshot) -> Vec<String> {
    let mut blockers = Vec::new();
    for (dimension, used, limit) in [
        ("input token", used.input_tokens, budget.max_input_tokens),
        ("output token", used.output_tokens, budget.max_output_tokens),
        (
            "token",
            used.input_tokens + used.output_tokens,
            budget.max_total_tokens,
        ),
        ("cost", used.cost_micros, budget.max_cost_micros),
        ("step", used.steps, budget.max_steps),
        ("tool call", used.tool_calls, budget.max_tool_calls),
        (
            "wall-clock",
            used.elapsed_ms / 1000,
            budget.max_wall_clock_secs,
        ),
    ] {
        if let Some(limit) = limit {
            if used >= limit {
                blockers.push(format!(
                    "{label} {dimension} budget exhausted ({used}/{limit})"
                ));
            }
        }
    }
    blockers
}

pub async fn goal_budget(
    transaction: &mut impl StatementSource,
    task: &TaskRecord,
    owner: &str,
) -> SurrealResult<Option<TaskGoalBudgetState>> {
    let Some(goal_id) = task.goal_id.clone() else {
        return Ok(None);
    };
    let goals: Vec<GoalRecord> = query(
        transaction,
        "SELECT * FROM $goal WHERE owner_id = $owner;",
        vec![("goal", value(goal_id.clone())), ("owner", value(owner))],
    )
    .await?;
    let goal = goals.into_iter().next().ok_or_else(|| {
        SurrealError::Record("task goal is missing or belongs to another owner".into())
    })?;
    goal_budget_for(transaction, owner, &goal).await
}

/// Budget accounting for a goal row the caller already read.
async fn goal_budget_for(
    transaction: &mut impl StatementSource,
    owner: &str,
    goal: &GoalRecord,
) -> SurrealResult<Option<TaskGoalBudgetState>> {
    let Some(raw) = goal.budget.as_deref() else {
        return Ok(None);
    };
    validate_budget(raw, false)?;
    let budget = serde_json::from_str(raw)
        .map_err(|error| SurrealError::Record(format!("invalid goal budget: {error}")))?;
    let tasks: Vec<IdRow> = query(
        transaction,
        "SELECT id FROM task WHERE goal_id = $goal AND owner_id = $owner LIMIT 10001;",
        vec![("goal", value(goal.id.clone())), ("owner", value(owner))],
    )
    .await?;
    if tasks.len() > MAX_BUDGET_RUNS {
        return Err(SurrealError::Record(
            "goal task accounting exceeds 10000 tasks".into(),
        ));
    }
    let snapshot = budget_snapshot(
        transaction,
        owner,
        tasks.into_iter().map(|row| row.id).collect(),
        None,
    )
    .await?;
    Ok(Some(TaskGoalBudgetState {
        goal_id: goal.record_id.clone(),
        budget,
        snapshot,
    }))
}

pub struct DispatchCheck {
    pub blockers: Vec<String>,
    pub fences: Vec<RecordId>,
}

pub async fn swarm_budget(
    transaction: &mut impl StatementSource,
    task: &TaskRecord,
    owner: &str,
) -> SurrealResult<Option<crate::SwarmBudgetState>> {
    let assignments: Vec<IdRow> = query(
        transaction,
        "SELECT in AS id FROM task_swarm WHERE out = $task LIMIT 2;",
        vec![("task", value(task.id.clone()))],
    )
    .await?;
    if assignments.len() > 1 {
        return Err(SurrealError::Record(
            "task has multiple swarm assignments".into(),
        ));
    }
    let Some(assignment) = assignments.first() else {
        return Ok(None);
    };
    let swarms: Vec<Swarm> = query(
        transaction,
        "SELECT * FROM $swarm;",
        vec![("swarm", value(assignment.id.clone()))],
    )
    .await?;
    let swarm = swarms
        .into_iter()
        .next()
        .ok_or_else(|| SurrealError::Record("assigned swarm is missing".into()))?;
    if swarm.owner_id != owner || swarm.goal_id != task.goal_id {
        return Err(SurrealError::Record(
            "task swarm crosses its owner/goal boundary".into(),
        ));
    }
    let config: SwarmBudget = match swarm.budget.as_deref() {
        Some(raw) => {
            validate_budget(raw, true)?;
            serde_json::from_str(raw)
                .map_err(|error| SurrealError::Record(format!("invalid swarm budget: {error}")))?
        }
        None => SwarmBudget::default(),
    };
    let snapshot = swarm_snapshot(transaction, owner, &swarm).await?;
    Ok(Some(crate::SwarmBudgetState {
        swarm_id: swarm.record_id,
        budget: config.run,
        snapshot,
    }))
}

/// Run-budget snapshot for one swarm row the caller already read.
async fn swarm_snapshot(
    transaction: &mut impl StatementSource,
    owner: &str,
    swarm: &Swarm,
) -> SurrealResult<BudgetSnapshot> {
    let tasks: Vec<IdRow> = query(
        transaction,
        "SELECT out AS id FROM task_swarm WHERE in = $swarm AND out.owner_id = $owner LIMIT 10001;",
        vec![("swarm", value(swarm.id.clone())), ("owner", value(owner))],
    )
    .await?;
    if tasks.len() > MAX_BUDGET_RUNS {
        return Err(SurrealError::Record(
            "swarm task accounting exceeds 10000 tasks".into(),
        ));
    }
    budget_snapshot(
        transaction,
        owner,
        tasks.into_iter().map(|row| row.id).collect(),
        swarm.started_at,
    )
    .await
}

/// Single-task admission: the same evaluation as [`check_many`] over one
/// candidate, for callers that are not a claim loop.
/// Single-task admission: the same evaluation as [`check_many`] over one
/// candidate, for callers that are not a claim loop.
pub async fn check(
    transaction: &mut impl StatementSource,
    task: &TaskRecord,
    owner: &str,
) -> SurrealResult<DispatchCheck> {
    let mut checks = check_many(transaction, std::slice::from_ref(task), owner).await?;
    checks.pop().ok_or_else(|| {
        SurrealError::Record("dispatch admission produced no result for the task".into())
    })
}

/// Admission for a whole candidate set: every read that does not depend on
/// the guarded claim runs once here (one statement per relation, grouped
/// counts per table) instead of once per candidate. The per-candidate
/// evaluation then only consults the prefetched rows plus the memoized goal
/// and swarm budget walks.
pub async fn check_many(
    transaction: &mut impl StatementSource,
    tasks: &[TaskRecord],
    owner: &str,
) -> SurrealResult<Vec<DispatchCheck>> {
    if tasks.is_empty() {
        return Ok(Vec::new());
    }
    let mut prefetch = DispatchPrefetch::read(transaction, tasks, owner).await?;
    let mut checks = Vec::with_capacity(tasks.len());
    for task in tasks {
        checks.push(check_prefetched(transaction, task, owner, &mut prefetch).await?);
    }
    Ok(checks)
}

/// Deduplicate record ids, keeping a stable (record key) order.
fn distinct(ids: impl Iterator<Item = RecordId>) -> Vec<RecordId> {
    ids.collect::<BTreeSet<_>>().into_iter().collect()
}

impl DispatchPrefetch {
    /// Read everything the candidate set shares, once.
    async fn read(
        transaction: &mut impl StatementSource,
        tasks: &[TaskRecord],
        owner: &str,
    ) -> SurrealResult<Self> {
        let task_ids: Vec<RecordId> = tasks.iter().map(|task| task.id.clone()).collect();
        let goal_ids = distinct(tasks.iter().filter_map(|task| task.goal_id.clone()));
        let bot_ids = distinct(tasks.iter().filter_map(|task| task.assigned_bot.clone()));
        let kill: Vec<KillSwitch> = query(
            transaction,
            "SELECT active FROM $id;",
            vec![("id", value(RecordId::new("kill_switch", "global")))],
        )
        .await?;
        let goals = read_goals(transaction, &goal_ids, owner).await?;
        let (dependency_links, dependencies) = read_dependencies(transaction, &task_ids).await?;
        let routes = read_routes(transaction, &task_ids, owner).await?;
        let (bots, bot_running) = read_bots(transaction, &bot_ids, owner).await?;
        let swarms = read_swarms(transaction, &task_ids, &bot_ids, owner).await?;
        let (bot_swarm_links, fallback_swarms) =
            read_fallback_swarms(transaction, tasks, &swarms.links, &bot_ids).await?;
        Ok(Self {
            kill_active: kill.iter().any(|row| row.active),
            goals,
            dependency_links,
            dependencies,
            routes,
            bots,
            bot_running,
            swarm_links: swarms.links,
            swarms: swarms.rows,
            swarm_members: swarms.members,
            swarm_running: swarms.running,
            swarm_attempts: swarms.attempts,
            bot_swarm_links,
            fallback_swarms,
            goal_budgets: BTreeMap::new(),
            swarm_snapshots: BTreeMap::new(),
        })
    }
}

/// The goal rows every candidate's goal resolves to, read in one statement.
async fn read_goals(
    transaction: &mut impl StatementSource,
    goal_ids: &[RecordId],
    owner: &str,
) -> SurrealResult<Vec<GoalRecord>> {
    if goal_ids.is_empty() {
        return Ok(Vec::new());
    }
    query(
        transaction,
        "SELECT * FROM goal WHERE owner_id = $owner AND id IN $goals;",
        vec![("owner", value(owner)), ("goals", value(goal_ids.to_vec()))],
    )
    .await
}

/// Dependency edges of the candidates and the rows they point at.
async fn read_dependencies(
    transaction: &mut impl StatementSource,
    task_ids: &[RecordId],
) -> SurrealResult<(Vec<TaskDependencyLink>, Vec<TaskRecord>)> {
    if task_ids.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let links: Vec<TaskDependencyLink> = query(
        transaction,
        "SELECT in AS task, out AS dependency FROM task_dep WHERE in IN $tasks;",
        vec![("tasks", value(task_ids.to_vec()))],
    )
    .await?;
    let dependency_ids = distinct(links.iter().map(|link| link.dependency.clone()));
    let dependencies: Vec<TaskRecord> = if dependency_ids.is_empty() {
        Vec::new()
    } else {
        query(
            transaction,
            "SELECT * FROM $ids;",
            vec![("ids", value(dependency_ids))],
        )
        .await?
    };
    Ok((links, dependencies))
}

/// Conditional routes targeting the candidates.
async fn read_routes(
    transaction: &mut impl StatementSource,
    task_ids: &[RecordId],
    owner: &str,
) -> SurrealResult<Vec<TaskRouteLink>> {
    if task_ids.is_empty() {
        return Ok(Vec::new());
    }
    query(
        transaction,
        "SELECT target_task_id AS task, resolved, taken FROM task_route \
         WHERE target_task_id IN $tasks AND owner_id = $owner;",
        vec![("tasks", value(task_ids.to_vec())), ("owner", value(owner))],
    )
    .await
}

/// Assigned bots and their running-task counts.
async fn read_bots(
    transaction: &mut impl StatementSource,
    bot_ids: &[RecordId],
    owner: &str,
) -> SurrealResult<(Vec<Bot>, Vec<BotRunningCount>)> {
    if bot_ids.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let bots: Vec<Bot> = query(
        transaction,
        "SELECT id, name, state, max_concurrency, paused_at, paused_reason FROM bot \
         WHERE owner_id = $owner AND id IN $bots;",
        vec![("owner", value(owner)), ("bots", value(bot_ids.to_vec()))],
    )
    .await?;
    let running: Vec<BotRunningCount> = query(
        transaction,
        "SELECT assigned_bot, count() AS total FROM task WHERE owner_id = $owner \
         AND assigned_bot IN $bots AND state = 'running' \
         AND lease_expires > time::now() GROUP BY assigned_bot;",
        vec![("owner", value(owner)), ("bots", value(bot_ids.to_vec()))],
    )
    .await?;
    Ok((bots, running))
}

/// The swarm-related rows read once for the candidate set.
struct SwarmReads {
    links: Vec<TaskSwarmLink>,
    rows: Vec<Swarm>,
    members: Vec<SwarmMemberCount>,
    running: Vec<SwarmRunningCount>,
    attempts: Vec<SwarmRunningCount>,
}

/// Swarm assignments of the candidates plus the rows and counts they need.
async fn read_swarms(
    transaction: &mut impl StatementSource,
    task_ids: &[RecordId],
    bot_ids: &[RecordId],
    owner: &str,
) -> SurrealResult<SwarmReads> {
    let empty = SwarmReads {
        links: Vec::new(),
        rows: Vec::new(),
        members: Vec::new(),
        running: Vec::new(),
        attempts: Vec::new(),
    };
    if task_ids.is_empty() {
        return Ok(empty);
    }
    let links: Vec<TaskSwarmLink> = query(
        transaction,
        "SELECT out AS task, in AS swarm FROM task_swarm WHERE out IN $tasks;",
        vec![("tasks", value(task_ids.to_vec()))],
    )
    .await?;
    let swarm_ids = distinct(links.iter().map(|link| link.swarm.clone()));
    let mut reads = SwarmReads { links, ..empty };
    if swarm_ids.is_empty() {
        return Ok(reads);
    }
    reads.rows = query(
        transaction,
        "SELECT * FROM $swarms;",
        vec![("swarms", value(swarm_ids.clone()))],
    )
    .await?;
    if !bot_ids.is_empty() {
        reads.members = query(
            transaction,
            "SELECT in AS swarm, out AS bot, count() AS total FROM swarm_member \
             WHERE in IN $swarms AND out IN $bots AND state = 'active' GROUP BY in, out;",
            vec![
                ("swarms", value(swarm_ids.clone())),
                ("bots", value(bot_ids.to_vec())),
            ],
        )
        .await?;
    }
    reads.running = query(
        transaction,
        "SELECT in AS swarm, count() AS total FROM task_swarm WHERE in IN $swarms \
         AND out.owner_id = $owner AND out.state = 'running' \
         AND out.lease_expires > time::now() GROUP BY in;",
        vec![
            ("swarms", value(swarm_ids.clone())),
            ("owner", value(owner)),
        ],
    )
    .await?;
    reads.attempts = query(
        transaction,
        "SELECT in AS swarm, count() AS total FROM task_swarm WHERE in IN $swarms \
         AND out.owner_id = $owner AND out.attempt > 0 GROUP BY in;",
        vec![("swarms", value(swarm_ids)), ("owner", value(owner))],
    )
    .await?;
    Ok(reads)
}

/// Swarms reachable from an assigned bot, used when a candidate has no swarm
/// assignment of its own. Skipped entirely when every candidate has one.
async fn read_fallback_swarms(
    transaction: &mut impl StatementSource,
    tasks: &[TaskRecord],
    swarm_links: &[TaskSwarmLink],
    bot_ids: &[RecordId],
) -> SurrealResult<(Vec<BotSwarmLink>, Vec<Swarm>)> {
    let needs_fallback = tasks
        .iter()
        .any(|task| !swarm_links.iter().any(|link| link.task == task.id));
    if !needs_fallback || bot_ids.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let links: Vec<BotSwarmLink> = query(
        transaction,
        "SELECT out AS bot, in AS swarm FROM swarm_member WHERE out IN $bots;",
        vec![("bots", value(bot_ids.to_vec()))],
    )
    .await?;
    let swarm_ids = distinct(links.iter().map(|link| link.swarm.clone()));
    let rows: Vec<Swarm> = if swarm_ids.is_empty() {
        Vec::new()
    } else {
        query(
            transaction,
            "SELECT * FROM $swarms;",
            vec![("swarms", value(swarm_ids))],
        )
        .await?
    };
    Ok((links, rows))
}

/// Per-candidate admission using the rows [`check_many`] read once.
async fn check_prefetched(
    transaction: &mut impl StatementSource,
    task: &TaskRecord,
    owner: &str,
    prefetch: &mut DispatchPrefetch,
) -> SurrealResult<DispatchCheck> {
    let mut result = DispatchCheck {
        blockers: Vec::new(),
        fences: Vec::new(),
    };
    let Some(goal) = check_goal_admission(transaction, task, owner, prefetch, &mut result).await?
    else {
        return Ok(result);
    };
    check_dependency_admission(task, owner, &goal, prefetch, &mut result)?;
    check_route_admission(task, prefetch, &mut result);
    let bot = match check_bot_admission(transaction, task, owner, prefetch, &mut result).await? {
        BotAdmission::Unavailable => return Ok(result),
        BotAdmission::Claimed(id) => Some(id),
        BotAdmission::None => None,
    };
    check_swarm_admission(
        transaction,
        task,
        owner,
        &goal,
        bot.as_ref(),
        prefetch,
        &mut result,
    )
    .await?;
    Ok(result)
}

/// Kill switch, cancellation, goal state and goal budget. Returns the goal id,
/// or `None` when the task has no goal at all (the check is then complete).
async fn check_goal_admission(
    transaction: &mut impl StatementSource,
    task: &TaskRecord,
    owner: &str,
    prefetch: &mut DispatchPrefetch,
    result: &mut DispatchCheck,
) -> SurrealResult<Option<RecordId>> {
    if prefetch.kill_active {
        result.blockers.push("global kill switch is engaged".into());
    }
    if task.cancel_requested {
        result
            .blockers
            .push("task cancellation has been requested".into());
    }
    let Some(goal) = task.goal_id.clone() else {
        result.blockers.push("task has no active goal".into());
        return Ok(None);
    };
    let goal_row = prefetch.goals.iter().find(|row| row.id == goal).cloned();
    if !goal_row.as_ref().is_some_and(|row| row.state == "active") {
        result.blockers.push("task goal is not active".into());
    }
    let Some(goal_row) = goal_row else {
        // The per-task goal read found nothing: `goal_budget` reported
        // exactly this error for it.
        return Err(SurrealError::Record(
            "task goal is missing or belongs to another owner".into(),
        ));
    };
    if let Some(state) =
        goal_budget_cached(transaction, owner, &goal_row, &mut prefetch.goal_budgets).await?
    {
        result.blockers.extend(budget_blockers(
            &format!("goal `{}`", state.goal_id),
            state.budget,
            state.snapshot,
        ));
    }
    Ok(Some(goal))
}

/// Dependency state and owner/goal boundary.
fn check_dependency_admission(
    task: &TaskRecord,
    owner: &str,
    goal: &RecordId,
    prefetch: &DispatchPrefetch,
    result: &mut DispatchCheck,
) -> SurrealResult<()> {
    for link in prefetch
        .dependency_links
        .iter()
        .filter(|link| link.task == task.id)
    {
        let Some(dependency) = prefetch
            .dependencies
            .iter()
            .find(|row| row.id == link.dependency)
        else {
            continue;
        };
        if dependency.owner_id != owner || dependency.goal_id.as_ref() != Some(goal) {
            return Err(SurrealError::Record(
                "task dependency crosses its owner/goal boundary".into(),
            ));
        }
        if !matches!(dependency.state.as_str(), "completed" | "skipped") {
            result.blockers.push(format!(
                "dependency `{}` is {}",
                dependency.record_id, dependency.state
            ));
        }
    }
    Ok(())
}

/// Conditional routes targeting the task.
fn check_route_admission(
    task: &TaskRecord,
    prefetch: &DispatchPrefetch,
    result: &mut DispatchCheck,
) {
    let routes: Vec<&TaskRouteLink> = prefetch
        .routes
        .iter()
        .filter(|route| route.task == task.id)
        .collect();
    if routes.iter().any(|route| !route.resolved) {
        result
            .blockers
            .push("conditional task routes are unresolved".into());
    } else if !routes.is_empty() && !routes.iter().any(|route| route.taken == Some(true)) {
        result
            .blockers
            .push("no conditional task route selected this task".into());
    }
}

/// What the bot lookup produced for the candidate.
enum BotAdmission {
    /// The task names no bot.
    None,
    /// The bot exists and passed validation; this is its id.
    Claimed(RecordId),
    /// The task names a bot this owner cannot see; admission stops here.
    Unavailable,
}

/// Bot state, pause and concurrency.
async fn check_bot_admission(
    transaction: &mut impl StatementSource,
    task: &TaskRecord,
    owner: &str,
    prefetch: &DispatchPrefetch,
    result: &mut DispatchCheck,
) -> SurrealResult<BotAdmission> {
    let Some(bot_id) = task.assigned_bot.clone() else {
        return Ok(BotAdmission::None);
    };
    let Some(bot) = prefetch.bots.iter().find(|bot| bot.id == bot_id) else {
        result
            .blockers
            .push("assigned bot is missing or unavailable to this owner".into());
        return Ok(BotAdmission::Unavailable);
    };
    let state = BotState::parse(&bot.state)
        .ok_or_else(|| SurrealError::Record("invalid persisted bot state".into()))?;
    if !state.is_dispatchable() {
        result
            .blockers
            .push(format!("bot `{}` is {}", bot.name, state.as_str()));
    }
    if bot.paused_at.is_some() || bot.paused_reason.is_some() {
        result.blockers.push(format!(
            "bot `{}` is paused: {}",
            bot.name,
            bot.paused_reason.as_deref().unwrap_or("operator pause")
        ));
    }
    if bot.max_concurrency <= 0 {
        return Err(SurrealError::Record("invalid bot concurrency limit".into()));
    }
    let active = if task.state == "running" {
        // The grouped count cannot exclude just this running task, so a
        // running candidate keeps the exact per-task count.
        let count: Vec<Count> = query(transaction,
            "SELECT count() AS total FROM task WHERE owner_id = $owner AND assigned_bot = $bot AND id != $task AND state = 'running' AND lease_expires > time::now() GROUP ALL;",
            vec![("owner", value(owner)), ("bot", value(bot_id)), ("task", value(task.id.clone()))],
        ).await?;
        count.first().map_or(0, |row| row.total)
    } else {
        prefetch
            .bot_running
            .iter()
            .find(|row| row.assigned_bot == bot_id)
            .map_or(0, |row| row.total)
    };
    if active >= bot.max_concurrency {
        result.blockers.push(format!(
            "bot `{}` concurrency cap reached ({active}/{})",
            bot.name, bot.max_concurrency
        ));
    }
    result.fences.push(bot.id.clone());
    Ok(BotAdmission::Claimed(bot.id.clone()))
}

/// Swarm assignment, membership, state, concurrency and budget.
async fn check_swarm_admission(
    transaction: &mut impl StatementSource,
    task: &TaskRecord,
    owner: &str,
    goal: &RecordId,
    bot: Option<&RecordId>,
    prefetch: &mut DispatchPrefetch,
    result: &mut DispatchCheck,
) -> SurrealResult<()> {
    let assigned: Vec<&TaskSwarmLink> = prefetch
        .swarm_links
        .iter()
        .filter(|link| link.task == task.id)
        .collect();
    if assigned.len() > 1 {
        return Err(SurrealError::Record(
            "task has multiple swarm assignments".into(),
        ));
    }
    let swarms = resolve_candidate_swarms(goal, bot, owner, prefetch, &assigned);
    if !assigned.is_empty() && swarms.is_empty() {
        result
            .blockers
            .push("assigned swarm no longer exists".into());
    }
    for swarm in swarms {
        check_one_swarm(
            transaction,
            task,
            owner,
            goal,
            bot,
            &swarm,
            prefetch,
            result,
        )
        .await?;
    }
    Ok(())
}

/// The swarm rows one candidate must evaluate: its assignment's swarm, or the
/// bot-member fallback when it has none.
fn resolve_candidate_swarms(
    goal: &RecordId,
    bot: Option<&RecordId>,
    owner: &str,
    prefetch: &DispatchPrefetch,
    assigned: &[&TaskSwarmLink],
) -> Vec<Swarm> {
    if let Some(assignment) = assigned.first() {
        prefetch
            .swarms
            .iter()
            .filter(|swarm| swarm.id == assignment.swarm)
            .cloned()
            .collect()
    } else if let Some(bot) = bot {
        prefetch
            .bot_swarm_links
            .iter()
            .filter(|link| &link.bot == bot)
            .filter_map(|link| {
                prefetch
                    .fallback_swarms
                    .iter()
                    .find(|swarm| swarm.id == link.swarm)
            })
            .filter(|swarm| swarm.owner_id == owner && swarm.goal_id.as_ref() == Some(goal))
            .cloned()
            .collect()
    } else {
        Vec::new()
    }
}

/// One swarm row against one candidate.
async fn check_one_swarm(
    transaction: &mut impl StatementSource,
    task: &TaskRecord,
    owner: &str,
    goal: &RecordId,
    bot: Option<&RecordId>,
    swarm: &Swarm,
    prefetch: &mut DispatchPrefetch,
    result: &mut DispatchCheck,
) -> SurrealResult<()> {
    if swarm.owner_id != owner || swarm.goal_id.as_ref() != Some(goal) {
        return Err(SurrealError::Record(
            "task swarm crosses its owner/goal boundary".into(),
        ));
    }
    if let Some(bot) = bot {
        let members = prefetch
            .swarm_members
            .iter()
            .find(|row| row.swarm == swarm.id && &row.bot == bot)
            .map_or(0, |row| row.total);
        if members == 0 {
            result.blockers.push(format!(
                "task is assigned to swarm `{}`, but its bot is no longer a member",
                swarm.record_id
            ));
            return Ok(());
        }
    }
    let state = SwarmState::parse(&swarm.state)
        .ok_or_else(|| SurrealError::Record("invalid persisted swarm state".into()))?;
    match state {
        SwarmState::Planning => {
            result
                .blockers
                .push(format!("swarm `{}` has not started", swarm.record_id));
            return Ok(());
        }
        SwarmState::Paused | SwarmState::Stalled => {
            result
                .blockers
                .push(format!("swarm `{}` is {}", swarm.record_id, state.as_str()));
            return Ok(());
        }
        SwarmState::Running | SwarmState::Aggregating => {}
        _ => return Ok(()),
    }
    if swarm.max_concurrency <= 0 {
        return Err(SurrealError::Record(
            "invalid swarm concurrency limit".into(),
        ));
    }
    let active = if task.state == "running" {
        let counts: Vec<Count> = query(transaction,
            "SELECT count() AS total FROM task_swarm WHERE in = $swarm AND out.owner_id = $owner AND out.id != $task AND out.state = 'running' AND out.lease_expires > time::now() GROUP ALL;",
            vec![("swarm", value(swarm.id.clone())), ("owner", value(owner)), ("task", value(task.id.clone()))],
        ).await?;
        counts.first().map_or(0, |row| row.total)
    } else {
        prefetch
            .swarm_running
            .iter()
            .find(|row| row.swarm == swarm.id)
            .map_or(0, |row| row.total)
    };
    if active >= swarm.max_concurrency {
        result.blockers.push(format!(
            "swarm `{}` concurrency cap reached",
            swarm.record_id
        ));
    }
    let budget: SwarmBudget = match swarm.budget.as_deref() {
        Some(raw) => {
            validate_budget(raw, true)?;
            serde_json::from_str(raw)
                .map_err(|error| SurrealError::Record(format!("invalid swarm budget: {error}")))?
        }
        None => SwarmBudget::default(),
    };
    if let Some(limit) = budget.max_tasks {
        let used = prefetch
            .swarm_attempts
            .iter()
            .find(|row| row.swarm == swarm.id)
            .map_or(0, |row| row.total);
        if used > i64::from(limit) || (task.attempt == 0 && used >= i64::from(limit)) {
            result.blockers.push(format!(
                "swarm `{}` task budget exhausted ({used}/{limit})",
                swarm.record_id
            ));
        }
    }
    let snapshot =
        swarm_snapshot_cached(transaction, owner, swarm, &mut prefetch.swarm_snapshots).await?;
    result.blockers.extend(budget_blockers(
        &format!("swarm `{}`", swarm.record_id),
        budget.run,
        snapshot,
    ));
    result.fences.push(swarm.id.clone());
    Ok(())
}

/// Goal budget for a goal row already read, computed once per goal per
/// admission pass.
async fn goal_budget_cached(
    transaction: &mut impl StatementSource,
    owner: &str,
    goal: &GoalRecord,
    cache: &mut BTreeMap<String, Option<TaskGoalBudgetState>>,
) -> SurrealResult<Option<TaskGoalBudgetState>> {
    if let Some(cached) = cache.get(&goal.record_id) {
        return Ok(cached.clone());
    }
    let budget = goal_budget_for(transaction, owner, goal).await?;
    cache.insert(goal.record_id.clone(), budget.clone());
    Ok(budget)
}

/// Swarm run snapshot for a swarm row already read, computed once per swarm
/// per admission pass.
async fn swarm_snapshot_cached(
    transaction: &mut impl StatementSource,
    owner: &str,
    swarm: &Swarm,
    cache: &mut BTreeMap<String, BudgetSnapshot>,
) -> SurrealResult<BudgetSnapshot> {
    if let Some(cached) = cache.get(&swarm.record_id) {
        return Ok(*cached);
    }
    let snapshot = swarm_snapshot(transaction, owner, swarm).await?;
    cache.insert(swarm.record_id.clone(), snapshot);
    Ok(snapshot)
}
