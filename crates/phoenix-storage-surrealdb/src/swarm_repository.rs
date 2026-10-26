//! Owner-scoped swarm records, membership, transitions, assignment and settlement.

use async_trait::async_trait;
use phoenix_core::{GoalId, PhoenixError, Result, SpecialistRole, SwarmId, SwarmState, TaskId};
use phoenix_storage::{
    SwarmBudget, SwarmMemberRow, SwarmRepository, SwarmRow, SwarmStrategy, SwarmTaskRow,
    TaskRepository, WorkforceEventRow, MAX_SWARM_CONCURRENCY, MAX_SWARM_MEMBERS,
};
use std::{
    collections::{HashMap, HashSet},
    str::FromStr,
    sync::Arc,
};
use surrealdb::types::{Datetime, RecordId, RecordIdKey, SurrealValue};

use crate::{engine::value, BotRecord, SurrealCoreStore};

#[derive(Debug, Clone, SurrealValue)]
struct SwarmRecord {
    record_id: String,
    owner_id: String,
    goal_id: Option<RecordId>,
    name: Option<String>,
    state: String,
    strategy: String,
    max_concurrency: i64,
    budget: Option<String>,
    plan_summary: Option<String>,
    result: Option<String>,
    error: Option<String>,
    terminal_reason: Option<String>,
    event_seq: i64,
    created_at: Datetime,
    updated_at: Datetime,
    started_at: Option<Datetime>,
    ended_at: Option<Datetime>,
}
#[derive(Debug, Clone, SurrealValue)]
struct MemberRecord {
    swarm_id: String,
    bot_id: String,
    role: Option<String>,
    state: String,
    joined_at: Datetime,
}
#[derive(Debug, Clone, SurrealValue)]
struct AssignmentRecord {
    task_id: String,
    bot_id: Option<String>,
}
#[derive(Debug, Clone, SurrealValue)]
struct EventRecord {
    record_id: String,
    entity_kind: String,
    entity_id: String,
    seq: i64,
    kind: String,
    from_state: Option<String>,
    to_state: Option<String>,
    actor: Option<String>,
    message: Option<String>,
    payload: String,
    created_at: Datetime,
}

#[derive(Clone)]
pub struct SurrealSwarmRepository {
    core: SurrealCoreStore,
    owner_id: String,
    tasks: Arc<dyn TaskRepository>,
}

impl SurrealSwarmRepository {
    pub fn new(
        core: SurrealCoreStore,
        owner_id: impl Into<String>,
        tasks: Arc<dyn TaskRepository>,
    ) -> Self {
        Self {
            core,
            owner_id: owner_id.into(),
            tasks,
        }
    }
    fn id(table: &str, key: &str) -> RecordId {
        RecordId::new(table, RecordIdKey::String(key.to_owned()))
    }
    fn key(id: &RecordId) -> String {
        match &id.key {
            RecordIdKey::String(v) => v.clone(),
            RecordIdKey::Uuid(v) => v.to_string(),
            RecordIdKey::Number(v) => v.to_string(),
            other => serde_json::to_string(other).unwrap_or_default(),
        }
    }
    fn error(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }
    fn row(r: SwarmRecord) -> SwarmRow {
        SwarmRow {
            id: r.record_id,
            goal_id: r.goal_id.as_ref().map(Self::key).unwrap_or_default(),
            name: r.name,
            state: r.state,
            strategy: r.strategy,
            max_concurrency: r.max_concurrency,
            budget: r.budget,
            plan_summary: r.plan_summary,
            result: r.result,
            error: r.error,
            terminal_reason: r.terminal_reason,
            created_at: r.created_at.to_string(),
            updated_at: Some(r.updated_at.to_string()),
            started_at: r.started_at.map(|v| v.to_string()),
            ended_at: r.ended_at.map(|v| v.to_string()),
        }
    }
    async fn get_record(&self, id: &str) -> Result<Option<SwarmRecord>> {
        self.core
            .engine()
            .query_with(
                "SELECT * FROM swarm WHERE id = $id AND owner_id = $owner LIMIT 1;",
                vec![
                    ("id", value(Self::id("swarm", id))),
                    ("owner", value(self.owner_id.clone())),
                ],
            )
            .await
            .map_err(Self::error)
            .map(|rows: Vec<SwarmRecord>| rows.into_iter().next())
    }
    async fn next_event_seq(&self, swarm_id: &str) -> Result<i64> {
        self.get_record(swarm_id)
            .await?
            .map(|r| r.event_seq)
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "swarm",
                id: swarm_id.into(),
            })
    }
}

#[async_trait]
impl SwarmRepository for SurrealSwarmRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn SwarmRepository> {
        Arc::new(Self::new(
            self.core.clone(),
            owner_id.to_owned(),
            self.tasks.clone(),
        ))
    }
    async fn create_swarm(
        &self,
        goal_id: GoalId,
        strategy: SwarmStrategy,
        name: Option<&str>,
        max_concurrency: u32,
        budget: Option<SwarmBudget>,
        plan_summary: Option<&str>,
        members: &[(String, Option<String>)],
        actor: &str,
    ) -> Result<SwarmRow> {
        if !(1..=MAX_SWARM_CONCURRENCY).contains(&max_concurrency) {
            return Err(PhoenixError::Invalid(format!(
                "swarm max_concurrency must be 1..{MAX_SWARM_CONCURRENCY}"
            )));
        }
        if members.is_empty() || members.len() > MAX_SWARM_MEMBERS {
            return Err(PhoenixError::Invalid(format!(
                "a swarm needs 1 to {MAX_SWARM_MEMBERS} member bots"
            )));
        }
        if strategy == SwarmStrategy::SequentialWorkflow && max_concurrency != 1 {
            return Err(PhoenixError::Invalid(
                "sequential_workflow swarms require max_concurrency = 1".into(),
            ));
        }
        let mut seen = HashSet::new();
        if members.iter().any(|(bot, _)| !seen.insert(bot.clone())) {
            return Err(PhoenixError::Invalid(
                "a bot is listed more than once".into(),
            ));
        }
        if members.iter().any(|(_, role)| {
            role.as_deref()
                .is_some_and(|role| SpecialistRole::parse(role).is_none())
        }) {
            return Err(PhoenixError::Invalid(
                "unknown specialist role in swarm membership".into(),
            ));
        }
        if self.tasks.get_goal(goal_id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "goal",
                id: goal_id.to_string(),
            });
        }
        let bot_ids = members
            .iter()
            .map(|(bot, _)| Self::id("bot", bot))
            .collect::<Vec<_>>();
        let bots: Vec<BotRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM bot WHERE id IN $bots AND owner_id=$owner AND state!='archived';",
                vec![
                    ("bots", value(bot_ids)),
                    ("owner", value(self.owner_id.clone())),
                ],
            )
            .await
            .map_err(Self::error)?;
        let found = bots
            .iter()
            .map(|bot| Self::key(&bot.id))
            .collect::<HashSet<_>>();
        for (bot, _) in members {
            if !found.contains(bot) {
                return Err(PhoenixError::NotFound {
                    entity: "bot",
                    id: bot.clone(),
                });
            }
        }
        let id = SwarmId::new().to_string();
        let budget = budget
            .map(|v| serde_json::to_string(&v).map_err(|e| PhoenixError::Invalid(e.to_string())))
            .transpose()?;
        let swarm = Self::id("swarm", &id);
        let event = uuid::Uuid::new_v4().to_string();
        let member_values = members
            .iter()
            .map(|(bot, role)| serde_json::json!({"bot_id":bot,"role":role}))
            .collect::<Vec<_>>();
        self.core.engine().execute_with("BEGIN TRANSACTION; CREATE $swarm CONTENT {record_id:$id,owner_id:$owner,goal_id:$goal,name:$name,state:'planning',strategy:$strategy,max_concurrency:$concurrency,budget:$budget,plan_summary:$summary,result:NONE,error:NONE,terminal_reason:NONE,event_seq:1,created_at:time::now(),updated_at:time::now(),started_at:NONE,ended_at:NONE}; CREATE type::record('workforce_event',$event) CONTENT {record_id:$event,owner_id:$owner,entity_kind:'swarm',entity_id:$id,seq:1,kind:'swarm.created',from_state:NONE,to_state:'planning',actor:$actor,message:NONE,payload:$payload,created_at:time::now()}; FOR $member IN $members { RELATE $swarm->swarm_member->type::record('bot',$member.bot_id) SET owner_id=$owner,kind='member',weight=1,role=$member.role,state='active',created_at=time::now(),joined_at=time::now(); }; COMMIT TRANSACTION;",vec![("swarm",value(swarm)),("id",value(id.clone())),("owner",value(self.owner_id.clone())),("goal",value(Self::id("goal",&goal_id.to_string()))),("name",value(name.map(str::to_owned))),("strategy",value(strategy.as_str().to_owned())),("concurrency",value(max_concurrency as i64)),("budget",value(budget)),("summary",value(plan_summary.map(str::to_owned))),("event",value(event)),("actor",value(actor.to_owned())),("payload",value(serde_json::json!({"goal_id":goal_id.to_string(),"members":member_values}).to_string())),("members",value(member_values))]).await.map_err(Self::error)?;
        self.get_swarm(&id)
            .await?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "swarm",
                id,
            })
    }
    async fn get_swarm(&self, id: &str) -> Result<Option<SwarmRow>> {
        self.get_record(id).await.map(|r| r.map(Self::row))
    }
    async fn list_swarms(
        &self,
        goal_id: Option<GoalId>,
        state: Option<&str>,
        limit: usize,
    ) -> Result<Vec<SwarmRow>> {
        if state.is_some_and(|s| SwarmState::parse(s).is_none()) {
            return Err(PhoenixError::Invalid("unknown swarm state".into()));
        }
        let rows:Vec<SwarmRecord>=self.core.engine().query_with("SELECT * FROM swarm WHERE owner_id=$owner AND ($goal=NONE OR goal_id=$goal) AND ($state=NONE OR state=$state) ORDER BY created_at DESC LIMIT $limit;",vec![("owner",value(self.owner_id.clone())),("goal",value(goal_id.map(|id|Self::id("goal",&id.to_string())))),("state",value(state.map(str::to_owned))),("limit",value(limit.clamp(1,500) as i64))]).await.map_err(Self::error)?;
        Ok(rows.into_iter().map(Self::row).collect())
    }
    async fn list_swarm_members(&self, id: &str) -> Result<Vec<SwarmMemberRow>> {
        if self.get_record(id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "swarm",
                id: id.into(),
            });
        }
        let rows:Vec<MemberRecord>=self.core.engine().query_with("SELECT in.record_id AS swarm_id,out.record_id AS bot_id,role,state,joined_at FROM swarm_member WHERE in=$swarm AND in.owner_id=$owner ORDER BY joined_at ASC,out.record_id ASC;",vec![("swarm",value(Self::id("swarm",id))),("owner",value(self.owner_id.clone()))]).await.map_err(Self::error)?;
        Ok(rows
            .into_iter()
            .map(|r| SwarmMemberRow {
                swarm_id: r.swarm_id,
                bot_id: r.bot_id,
                role: r.role,
                state: r.state,
                joined_at: r.joined_at.to_string(),
            })
            .collect())
    }
    async fn list_swarm_tasks(&self, id: &str) -> Result<Vec<SwarmTaskRow>> {
        if self.get_record(id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "swarm",
                id: id.into(),
            });
        }
        let rows:Vec<AssignmentRecord>=self.core.engine().query_with("SELECT out.record_id AS task_id, out.assigned_bot.record_id AS bot_id FROM task_swarm WHERE in=$swarm AND in.owner_id=$owner ORDER BY assigned_at ASC,out.record_id ASC LIMIT 500;",vec![("swarm",value(Self::id("swarm",id))),("owner",value(self.owner_id.clone()))]).await.map_err(Self::error)?;
        let mut out = Vec::new();
        for row in rows {
            let tid =
                TaskId::from_str(&row.task_id).map_err(|e| PhoenixError::Storage(e.to_string()))?;
            if let Some(task) = self.tasks.get_task(tid).await? {
                out.push(SwarmTaskRow {
                    assigned_bot: row.bot_id,
                    task,
                })
            }
        }
        Ok(out)
    }
    async fn add_swarm_member(
        &self,
        swarm_id: &str,
        bot_id: &str,
        role: Option<&str>,
        actor: &str,
    ) -> Result<SwarmMemberRow> {
        if role.is_some_and(|value| SpecialistRole::parse(value).is_none()) {
            return Err(PhoenixError::Invalid("unknown specialist role".into()));
        }
        let s = Self::id("swarm", swarm_id);
        let b = Self::id("bot", bot_id);
        let event = uuid::Uuid::new_v4().to_string();
        self.core.engine().execute_with("BEGIN TRANSACTION; LET $s=SELECT * FROM swarm WHERE id=$swarm AND owner_id=$owner AND state='planning'; IF array::len($s)=0 {THROW 'swarm is missing or no longer planning';}; LET $b=SELECT * FROM bot WHERE id=$bot AND owner_id=$owner AND state!='archived'; IF array::len($b)=0 {THROW 'bot not found';}; LET $e=SELECT * FROM swarm_member WHERE in=$swarm AND out=$bot; IF array::len($e)>0 {THROW 'bot is already a swarm member';}; LET $count=SELECT count() AS total FROM swarm_member WHERE in=$swarm GROUP ALL; IF $count[0].total >= $max_members {THROW 'swarm member limit reached';}; UPDATE $swarm SET event_seq=event_seq+1,updated_at=time::now(); RELATE $swarm->swarm_member->$bot SET owner_id=$owner,kind='member',weight=1,role=$role,state='active',created_at=time::now(),joined_at=time::now(); CREATE type::record('workforce_event',$event) CONTENT {record_id:$event,owner_id:$owner,entity_kind:'swarm',entity_id:$swarm_key,seq:$s[0].event_seq+1,kind:'swarm.member_added',from_state:'planning',to_state:'planning',actor:$actor,message:NONE,payload:$payload,created_at:time::now()}; COMMIT TRANSACTION;",vec![("swarm",value(s)),("swarm_key",value(swarm_id.to_owned())),("bot",value(b)),("owner",value(self.owner_id.clone())),("role",value(role.map(str::to_owned))),("max_members",value(MAX_SWARM_MEMBERS as i64)),("event",value(event)),("actor",value(actor.to_owned())),("payload",value(serde_json::json!({"bot_id":bot_id,"role":role}).to_string()))]).await.map_err(Self::error)?;
        self.list_swarm_members(swarm_id)
            .await?
            .into_iter()
            .find(|m| m.bot_id == bot_id)
            .ok_or_else(|| PhoenixError::Storage("swarm member write was not readable".into()))
    }
    async fn start_swarm(&self, id: &str, actor: &str) -> Result<(SwarmRow, usize)> {
        let current = self
            .get_record(id)
            .await?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "swarm",
                id: id.into(),
            })?;
        let from = SwarmState::parse(&current.state)
            .ok_or_else(|| PhoenixError::Storage("invalid persisted swarm state".into()))?;
        from.transition_to(SwarmState::Running)?;
        if self.list_swarm_members(id).await?.is_empty() {
            return Err(PhoenixError::Invalid(
                "a swarm needs at least one member bot".into(),
            ));
        }
        let goal_id = current.goal_id.as_ref().map(Self::key).unwrap_or_default();
        let goal = GoalId::from_str(&goal_id).map_err(|e| PhoenixError::Storage(e.to_string()))?;
        let goals: Vec<crate::GoalRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM goal WHERE id=$goal AND owner_id=$owner AND state='active' LIMIT 1;",
                vec![
                    ("goal", value(Self::id("goal", &goal.to_string()))),
                    ("owner", value(self.owner_id.clone())),
                ],
            )
            .await
            .map_err(Self::error)?;
        if goals.is_empty() {
            return Err(PhoenixError::Invalid(
                "only an active goal can start a swarm".into(),
            ));
        }
        let tasks = self.tasks.list_goal_task_graph_rows(goal).await?;
        let edges = self.tasks.list_goal_task_dependency_edges(goal).await?;
        let strategy = match current.strategy.as_str() {
            "goal_dag" => SwarmStrategy::GoalDag,
            "sequential_workflow" => SwarmStrategy::SequentialWorkflow,
            "concurrent_workflow" => SwarmStrategy::ConcurrentWorkflow,
            "agent_rearrange" => SwarmStrategy::AgentRearrange,
            v => {
                return Err(PhoenixError::Storage(format!(
                    "unknown persisted swarm strategy `{v}`"
                )))
            }
        };
        let mut indegree = HashMap::<String, usize>::new();
        let mut outdegree = HashMap::<String, usize>::new();
        for task in &tasks {
            indegree.insert(task.id.clone(), 0);
            outdegree.insert(task.id.clone(), 0);
        }
        for (task, dep) in &edges {
            if let Some(n) = indegree.get_mut(task) {
                *n += 1;
            }
            if let Some(n) = outdegree.get_mut(dep) {
                *n += 1;
            }
        }
        match strategy {
            SwarmStrategy::SequentialWorkflow => {
                if current.max_concurrency != 1
                    || tasks.is_empty()
                    || edges.len() != tasks.len() - 1
                    || indegree.values().any(|n| *n > 1)
                    || outdegree.values().any(|n| *n > 1)
                {
                    return Err(PhoenixError::Invalid("sequential_workflow requires one non-branching task chain and max_concurrency = 1".into()));
                }
            }
            SwarmStrategy::ConcurrentWorkflow if !edges.is_empty() => {
                return Err(PhoenixError::Invalid(
                    "concurrent_workflow requires independent tasks with no dependency edges"
                        .into(),
                ))
            }
            _ => {}
        }
        let members = self.list_swarm_members(id).await?;
        let member_ids = members
            .iter()
            .map(|member| Self::id("bot", &member.bot_id))
            .collect::<Vec<_>>();
        let bots: Vec<BotRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM bot WHERE id IN $bots AND owner_id=$owner AND state='active' AND paused_at=NONE;",
                vec![("bots", value(member_ids)), ("owner", value(self.owner_id.clone()))],
            )
            .await
            .map_err(Self::error)?;
        let eligible_by_id = bots
            .into_iter()
            .map(|bot| (Self::key(&bot.id), bot.role.unwrap_or_default()))
            .collect::<HashMap<_, _>>();
        let eligible = members
            .into_iter()
            .filter_map(|member| {
                eligible_by_id
                    .get(&member.bot_id)
                    .map(|role| (member.bot_id, role.clone()))
            })
            .collect::<Vec<_>>();
        if eligible.is_empty() {
            return Err(PhoenixError::Invalid(
                "no member bot is dispatchable (all paused, suspended or archived)".into(),
            ));
        }
        let kill: Vec<serde_json::Value> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM kill_switch WHERE id='global' AND active=true LIMIT 1;",
                vec![],
            )
            .await
            .map_err(Self::error)?;
        if !kill.is_empty() {
            return Err(PhoenixError::Invalid(
                "the bot fleet kill switch is active".into(),
            ));
        }
        let mut load: HashMap<String, u64> =
            eligible.iter().map(|(id, _)| (id.clone(), 0)).collect();
        let mut assigned = 0;
        for task in tasks.iter().filter(|t| {
            t.assigned_bot.is_none()
                && ["pending", "ready", "waiting_dependency", "retrying"]
                    .contains(&t.state.as_str())
        }) {
            let links:Vec<AssignmentRecord>=self.core.engine().query_with("SELECT out.record_id AS task_id FROM task_swarm WHERE out=$task AND in.owner_id=$owner LIMIT 1;",vec![("task",value(Self::id("task",&task.id))),("owner",value(self.owner_id.clone()))]).await.map_err(Self::error)?;
            if !links.is_empty() {
                continue;
            }
            let chosen = task
                .role
                .as_ref()
                .and_then(|r| eligible.iter().find(|(_, role)| role == r))
                .or_else(|| {
                    eligible
                        .iter()
                        .min_by_key(|(id, _)| (load.get(id).copied().unwrap_or(0), id.clone()))
                })
                .map(|(id, _)| id.clone());
            let Some(bot) = chosen else { continue };
            let edge_id = uuid::Uuid::new_v4().to_string();
            self.core.engine().execute_with("BEGIN TRANSACTION; LET $s=SELECT * FROM swarm WHERE id=$swarm AND owner_id=$owner AND state='planning'; IF array::len($s)=0 {THROW 'swarm is no longer planning';}; LET $t=UPDATE $task SET assigned_bot=$bot,updated_at=time::now() WHERE owner_id=$owner AND assigned_bot=NONE AND state IN ['pending','ready','waiting_dependency','retrying'] RETURN AFTER; IF array::len($t)=0 {THROW 'task assignment changed concurrently';}; RELATE $swarm->task_swarm->$task SET owner_id=$owner,kind='assigned',assigned_at=time::now(); COMMIT TRANSACTION;",vec![("swarm",value(Self::id("swarm",id))),("task",value(Self::id("task",&task.id))),("bot",value(Self::id("bot",&bot))),("owner",value(self.owner_id.clone()))]).await.map_err(Self::error)?;
            let _ = edge_id;
            *load.entry(bot).or_default() += 1;
            assigned += 1;
        }
        let seq = self.next_event_seq(id).await? + 1;
        let event = uuid::Uuid::new_v4().to_string();
        self.core.engine().execute_with("BEGIN TRANSACTION; LET $u=UPDATE $swarm SET state='running',started_at=time::now(),updated_at=time::now(),error=NONE,event_seq=$seq+1 WHERE owner_id=$owner AND state='planning' RETURN AFTER; IF array::len($u)=0 {THROW 'swarm state changed concurrently';}; CREATE type::record('workforce_event',$event) CONTENT {record_id:$event,owner_id:$owner,entity_kind:'swarm',entity_id:$id,seq:$seq,kind:'swarm.state_changed',from_state:'planning',to_state:'running',actor:$actor,message:NONE,payload:$payload,created_at:time::now()}; CREATE type::record('workforce_event',$started_event) CONTENT {record_id:$started_event,owner_id:$owner,entity_kind:'swarm',entity_id:$id,seq:$seq+1,kind:'swarm.started',from_state:NONE,to_state:NONE,actor:$actor,message:NONE,payload:$payload,created_at:time::now()}; COMMIT TRANSACTION;",vec![("swarm",value(Self::id("swarm",id))),("owner",value(self.owner_id.clone())),("seq",value(seq)),("event",value(event)),("started_event",value(uuid::Uuid::new_v4().to_string())),("id",value(id.to_owned())),("actor",value(actor.to_owned())),("payload",value(serde_json::json!({"assigned_tasks":assigned,"members":eligible.len()}).to_string()))]).await.map_err(Self::error)?;
        let row = self
            .get_swarm(id)
            .await?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "swarm",
                id: id.into(),
            })?;
        Ok((row, assigned))
    }
    async fn transition_swarm_state(
        &self,
        id: &str,
        next: SwarmState,
        actor: &str,
        reason: Option<&str>,
    ) -> Result<SwarmRow> {
        let r = self
            .get_record(id)
            .await?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "swarm",
                id: id.into(),
            })?;
        let from = SwarmState::parse(&r.state)
            .ok_or_else(|| PhoenixError::Storage("invalid persisted swarm state".into()))?;
        from.transition_to(next)?;
        let seq = r.event_seq + 1;
        let event = uuid::Uuid::new_v4().to_string();
        self.core.engine().execute_with("BEGIN TRANSACTION; LET $u=UPDATE $swarm SET state=$next,updated_at=time::now(),event_seq=$seq,ended_at=IF $terminal {time::now()} ELSE {ended_at} END,terminal_reason=IF $terminal {$reason} ELSE {terminal_reason} END WHERE owner_id=$owner AND state=$from RETURN AFTER; IF array::len($u)=0 {THROW 'swarm state changed concurrently';}; CREATE type::record('workforce_event',$event) CONTENT {record_id:$event,owner_id:$owner,entity_kind:'swarm',entity_id:$id,seq:$seq,kind:'swarm.state_changed',from_state:$from,to_state:$next,actor:$actor,message:$reason,payload:'{}',created_at:time::now()}; COMMIT TRANSACTION;",vec![("swarm",value(Self::id("swarm",id))),("owner",value(self.owner_id.clone())),("next",value(next.as_str())),("from",value(from.as_str())),("seq",value(seq)),("terminal",value(next.is_terminal())),("reason",value(reason.map(str::to_owned))),("event",value(event)),("id",value(id.to_owned())),("actor",value(actor.to_owned()))]).await.map_err(Self::error)?;
        self.get_swarm(id)
            .await?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "swarm",
                id: id.into(),
            })
    }
    async fn swarm_events(&self, id: &str, limit: usize) -> Result<Vec<WorkforceEventRow>> {
        if self.get_record(id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "swarm",
                id: id.into(),
            });
        }
        let rows:Vec<EventRecord>=self.core.engine().query_with("SELECT * FROM workforce_event WHERE owner_id=$owner AND entity_kind='swarm' AND entity_id=$id ORDER BY seq DESC LIMIT $limit;",vec![("owner",value(self.owner_id.clone())),("id",value(id.to_owned())),("limit",value(limit.clamp(1,500) as i64))]).await.map_err(Self::error)?;
        Ok(rows
            .into_iter()
            .map(|e| WorkforceEventRow {
                id: e.record_id,
                entity_kind: e.entity_kind,
                entity_id: e.entity_id,
                seq: e.seq,
                kind: e.kind,
                from_state: e.from_state,
                to_state: e.to_state,
                actor: e.actor,
                message: e.message,
                payload: e.payload,
                created_at: e.created_at.to_string(),
            })
            .collect())
    }
    async fn remove_swarm_member(&self, id: &str, bot_id: &str) -> Result<()> {
        let event = uuid::Uuid::new_v4().to_string();
        let seq = self.next_event_seq(id).await? + 1;
        self.core.engine().execute_with("BEGIN TRANSACTION; LET $s=SELECT * FROM swarm WHERE id=$swarm AND owner_id=$owner AND state='planning'; IF array::len($s)=0 {THROW 'members can only be removed while a swarm is planning';}; LET $d=DELETE swarm_member WHERE in=$swarm AND out=$bot AND in.owner_id=$owner RETURN BEFORE; IF array::len($d)=0 {THROW 'bot is not a member of this swarm';}; UPDATE $swarm SET event_seq=$seq,updated_at=time::now(); CREATE type::record('workforce_event',$event) CONTENT {record_id:$event,owner_id:$owner,entity_kind:'swarm',entity_id:$id,seq:$seq,kind:'swarm.member_removed',from_state:'planning',to_state:'planning',actor:$actor,message:NONE,payload:$payload,created_at:time::now()}; COMMIT TRANSACTION;",vec![("swarm",value(Self::id("swarm",id))),("bot",value(Self::id("bot",bot_id))),("owner",value(self.owner_id.clone())),("seq",value(seq)),("event",value(event)),("id",value(id.to_owned())),("actor",value("operator".to_owned())),("payload",value(serde_json::json!({"bot_id":bot_id}).to_string()))]).await.map_err(Self::error)
    }
    async fn settle_swarms_for_goal(&self, goal_id: GoalId) -> Result<Vec<(String, SwarmState)>> {
        let rows = self
            .list_swarms(Some(goal_id), Some("running"), 500)
            .await?;
        let mut settled = Vec::new();
        for swarm in rows {
            let assigned = self.list_swarm_tasks(&swarm.id).await?;
            if assigned.is_empty() {
                continue;
            }
            let total = assigned.len();
            let completed = assigned
                .iter()
                .filter(|r| ["completed", "skipped"].contains(&r.task.state.as_str()))
                .count();
            let failed = assigned.iter().filter(|r| r.task.state == "failed").count();
            let cancelled = assigned
                .iter()
                .filter(|r| r.task.state == "cancelled")
                .count();
            let running = assigned
                .iter()
                .filter(|r| r.task.state == "running")
                .count();
            let nonterminal = assigned
                .iter()
                .filter(|r| {
                    !["completed", "skipped", "failed", "cancelled"]
                        .contains(&r.task.state.as_str())
                })
                .count();
            let budget: Option<SwarmBudget> = swarm
                .budget
                .as_deref()
                .map(serde_json::from_str)
                .transpose()
                .map_err(Self::error)?;
            let (next, reason) = if nonterminal == 0 {
                if cancelled == total {
                    (
                        SwarmState::Cancelled,
                        Some("all tasks cancelled".to_owned()),
                    )
                } else if completed == 0 {
                    (SwarmState::Failed, Some("no task completed".to_owned()))
                } else if failed + cancelled > 0 {
                    (
                        SwarmState::PartialSuccess,
                        Some(format!(
                            "{completed} completed, {} not completed",
                            failed + cancelled
                        )),
                    )
                } else {
                    (SwarmState::Completed, None)
                }
            } else if running == 0
                && budget.as_ref().and_then(|b| b.max_tasks).is_some_and(|n| {
                    assigned.iter().filter(|r| r.task.attempts > 0).count() >= n as usize
                })
            {
                (
                    SwarmState::BudgetExhausted,
                    Some("max_tasks_budget_exhausted".into()),
                )
            } else {
                continue;
            };
            let mut excerpts = Vec::new();
            for r in assigned.iter().take(64) {
                let mut result = r.task.result.clone();
                if result.as_ref().is_some_and(|v| v.len() > 4096) {
                    result = result.map(|v| v.chars().take(4096).collect());
                }
                excerpts.push(serde_json::json!({"id":r.task.id,"title":r.task.title,"state":r.task.state,"result":result}));
            }
            let report=serde_json::json!({"total":total,"completed":completed,"failed":failed,"cancelled":cancelled,"truncated":total>64,"tasks":excerpts}).to_string();
            let seq = self.next_event_seq(&swarm.id).await? + 1;
            let event = uuid::Uuid::new_v4().to_string();
            self.core.engine().execute_with("BEGIN TRANSACTION; LET $u=UPDATE $swarm SET state=$next,updated_at=time::now(),ended_at=time::now(),terminal_reason=$reason,result=$result,event_seq=$seq WHERE owner_id=$owner AND state='running' RETURN AFTER; IF array::len($u)=0 {THROW 'swarm state changed concurrently';}; CREATE type::record('workforce_event',$event) CONTENT {record_id:$event,owner_id:$owner,entity_kind:'swarm',entity_id:$id,seq:$seq,kind:'swarm.settled',from_state:'running',to_state:$next,actor:'scheduler',message:$reason,payload:$payload,created_at:time::now()}; COMMIT TRANSACTION;",vec![("swarm",value(Self::id("swarm",&swarm.id))),("next",value(next.as_str())),("owner",value(self.owner_id.clone())),("reason",value(reason.clone())),("result",value(report)),("seq",value(seq)),("event",value(event)),("id",value(swarm.id.clone())),("payload",value(serde_json::json!({"total":total,"completed":completed,"failed":failed,"cancelled":cancelled,"non_terminal":nonterminal}).to_string()))]).await.map_err(Self::error)?;
            settled.push((swarm.id, next));
        }
        Ok(settled)
    }
}
