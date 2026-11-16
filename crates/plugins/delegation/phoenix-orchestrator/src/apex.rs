use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Refusal {
    EmergencyStop,
    TerminalState {
        subject: String,
        state: String,
    },
    ApprovalRequired {
        action: String,
    },
    NotAllowed {
        action: String,
    },
    BudgetExhausted {
        budget: usize,
    },
    LockHeld {
        lock: String,
        holder: String,
    },
}

impl Refusal {
    pub fn as_str(&self) -> &'static str {
        match self {
            Refusal::EmergencyStop => "emergency_stop",
            Refusal::TerminalState { .. } => "terminal_state",
            Refusal::ApprovalRequired { .. } => "approval_required",
            Refusal::NotAllowed { .. } => "not_allowed",
            Refusal::BudgetExhausted { .. } => "budget_exhausted",
            Refusal::LockHeld { .. } => "lock_held",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutonomyContract {
    pub max_decisions_per_cycle: usize,
    pub allowed_actions: BTreeSet<String>,
    pub require_approval: BTreeSet<String>,
}

impl Default for AutonomyContract {
    fn default() -> Self {
        let mut allowed = BTreeSet::new();
        allowed.insert("delegate".to_string());
        allowed.insert("notify".to_string());
        allowed.insert("record".to_string());
        Self {
            max_decisions_per_cycle: 8,
            allowed_actions: allowed,
            require_approval: BTreeSet::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecisionCandidate {
    pub action: String,
    pub subject: String,
    pub rationale: String,
    #[serde(default)]
    pub approved: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decision {
    pub action: String,
    pub subject: String,
    pub rationale: String,
    pub awaiting_approval: bool,
    pub cycle: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecisionCycle {
    pub decisions: Vec<Decision>,
    pub refusals: Vec<Refusal>,
    pub ran: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubjectState {
    pub id: String,
    pub state: String,
}

pub const TERMINAL_STATES: &[&str] = &["archived", "cancelled", "rejected", "failed_permanently"];

pub fn is_terminal(state: &str) -> bool {
    TERMINAL_STATES.contains(&state.trim().to_lowercase().as_str())
}

pub fn decide(
    contract: &AutonomyContract,
    emergency_stopped: bool,
    subjects: &[SubjectState],
    candidates: &[DecisionCandidate],
) -> DecisionCycle {
    let mut decisions = Vec::new();
    let mut refusals = Vec::new();

    if emergency_stopped {
        return DecisionCycle {
            decisions,
            refusals: vec![Refusal::EmergencyStop],
            ran: false,
        };
    }

    let states: BTreeMap<&str, &str> = subjects
        .iter()
        .map(|subject| (subject.id.as_str(), subject.state.as_str()))
        .collect();

    'outer: for candidate in candidates {
        let state = states.get(candidate.subject.as_str()).copied();
        if let Some(state) = state {
            if is_terminal(state) {
                refusals.push(Refusal::TerminalState {
                    subject: candidate.subject.clone(),
                    state: state.to_string(),
                });
                continue;
            }
        }

        if !contract.allowed_actions.contains(&candidate.action) {
            refusals.push(Refusal::NotAllowed {
                action: candidate.action.clone(),
            });
            continue;
        }

        let awaiting = contract.require_approval.contains(&candidate.action) && !candidate.approved;
        if awaiting {
            refusals.push(Refusal::ApprovalRequired {
                action: candidate.action.clone(),
            });
        }

        if decisions.len() >= contract.max_decisions_per_cycle {
            refusals.push(Refusal::BudgetExhausted {
                budget: contract.max_decisions_per_cycle,
            });
            break 'outer;
        }

        decisions.push(Decision {
            action: candidate.action.clone(),
            subject: candidate.subject.clone(),
            rationale: candidate.rationale.clone(),
            awaiting_approval: awaiting,
            cycle: decisions.len() + 1,
        });
    }

    DecisionCycle {
        decisions,
        refusals,
        ran: true,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusProjection {
    pub emergency_stopped: bool,
    pub contract: AutonomyContract,
    pub last_cycle_decisions: usize,
    pub last_cycle_refusals: Vec<String>,
    pub held_locks: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ControlPlane {
    pub contract: AutonomyContract,
    emergency_stopped: bool,
    locks: BTreeMap<String, LockEntry>,
    last_cycle_decisions: usize,
    last_cycle_refusals: Vec<Refusal>,
}

impl Default for ControlPlane {
    fn default() -> Self {
        Self {
            contract: AutonomyContract::default(),
            emergency_stopped: false,
            locks: BTreeMap::new(),
            last_cycle_decisions: 0,
            last_cycle_refusals: Vec::new(),
        }
    }
}

impl ControlPlane {
    pub fn with_contract(contract: AutonomyContract) -> Self {
        Self {
            contract,
            ..Self::default()
        }
    }

    pub fn status(&self) -> StatusProjection {
        StatusProjection {
            emergency_stopped: self.emergency_stopped,
            contract: self.contract.clone(),
            last_cycle_decisions: self.last_cycle_decisions,
            last_cycle_refusals: self
                .last_cycle_refusals
                .iter()
                .map(|refusal| refusal.as_str().to_string())
                .collect(),
            held_locks: self.locks.keys().cloned().collect(),
        }
    }

    pub fn engage_emergency_stop(&mut self) {
        self.emergency_stopped = true;
        self.locks.clear();
    }

    pub fn release_emergency_stop(&mut self) {
        self.emergency_stopped = false;
    }

    pub fn record_cycle(&mut self, cycle: &DecisionCycle) {
        self.last_cycle_decisions = cycle.decisions.len();
        self.last_cycle_refusals = cycle.refusals.clone();
    }

    pub fn run_cycle(
        &mut self,
        subjects: &[SubjectState],
        candidates: &[DecisionCandidate],
    ) -> DecisionCycle {
        let stopped = self.emergency_stopped;
        let cycle = decide(&self.contract, stopped, subjects, candidates);
        self.record_cycle(&cycle);
        cycle
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockEntry {
    pub holder: String,
    pub taken_at: i64,
    pub expires_at: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockRegistry {
    locks: BTreeMap<String, LockEntry>,
}

impl LockRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn acquire(
        &mut self,
        name: &str,
        holder: &str,
        ttl_ms: i64,
        now: i64,
    ) -> Result<(), Refusal> {
        if let Some(entry) = self.locks.get(name) {
            if entry.holder != holder && entry.expires_at > now {
                return Err(Refusal::LockHeld {
                    lock: name.to_string(),
                    holder: entry.holder.clone(),
                });
            }
        }
        self.locks.insert(
            name.to_string(),
            LockEntry {
                holder: holder.to_string(),
                taken_at: now,
                expires_at: now + ttl_ms.max(1),
            },
        );
        Ok(())
    }

    pub fn release(&mut self, name: &str, holder: &str) -> bool {
        match self.locks.get(name) {
            Some(entry) if entry.holder == holder => {
                self.locks.remove(name);
                true
            }
            _ => false,
        }
    }

    pub fn held(&self, now: i64) -> Vec<(String, String)> {
        self.locks
            .iter()
            .filter(|(_, entry)| entry.expires_at > now)
            .map(|(name, entry)| (name.clone(), entry.holder.clone()))
            .collect()
    }

    pub fn entry(&self, name: &str, now: i64) -> Option<&LockEntry> {
        self.locks.get(name).filter(|entry| entry.expires_at > now)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApexAgentRole {
    Executive,
    Planner,
    Worker,
    Reviewer,
    Observer,
}

impl ApexAgentRole {
    pub fn as_str(self) -> &'static str {
        match self {
            ApexAgentRole::Executive => "executive",
            ApexAgentRole::Planner => "planner",
            ApexAgentRole::Worker => "worker",
            ApexAgentRole::Reviewer => "reviewer",
            ApexAgentRole::Observer => "observer",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value.trim().to_lowercase().as_str() {
            "executive" => ApexAgentRole::Executive,
            "planner" => ApexAgentRole::Planner,
            "worker" => ApexAgentRole::Worker,
            "reviewer" => ApexAgentRole::Reviewer,
            "observer" => ApexAgentRole::Observer,
            _ => return None,
        })
    }

    pub fn specialization(self) -> &'static str {
        match self {
            ApexAgentRole::Executive => "decides under the autonomy contract; never edits the tree",
            ApexAgentRole::Planner => "turns a goal into a bounded plan; never runs it",
            ApexAgentRole::Worker => "runs one step of a plan in an isolated workspace",
            ApexAgentRole::Reviewer => "checks finished work against the acceptance contract",
            ApexAgentRole::Observer => "reads and reports; never writes",
        }
    }

    pub fn delegation_limit(self) -> usize {
        match self {
            ApexAgentRole::Executive => 4,
            ApexAgentRole::Planner => 2,
            ApexAgentRole::Worker => 1,
            ApexAgentRole::Reviewer => 0,
            ApexAgentRole::Observer => 0,
        }
    }

    pub fn requires_isolated_workspace(self) -> bool {
        matches!(self, ApexAgentRole::Worker)
    }

    pub fn is_reviewer(self) -> bool {
        matches!(self, ApexAgentRole::Reviewer)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSpawnRequest {
    pub role: ApexAgentRole,
    pub ephemeral: bool,
    pub isolated_workspace: bool,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSpawnResult {
    pub accepted: bool,
    pub agent_id: Option<String>,
    pub refusals: Vec<Refusal>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentFactory {
    taken_names: BTreeSet<String>,
}

impl Default for AgentFactory {
    fn default() -> Self {
        Self {
            taken_names: BTreeSet::new(),
        }
    }
}

impl AgentFactory {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn spawn(
        &mut self,
        request: &AgentSpawnRequest,
        emergency_stopped: bool,
    ) -> AgentSpawnResult {
        let mut refusals = Vec::new();
        if emergency_stopped {
            refusals.push(Refusal::EmergencyStop);
        }
        if request.role.requires_isolated_workspace() && !request.isolated_workspace {
            refusals.push(Refusal::NotAllowed {
                action: "spawn without an isolated workspace".to_string(),
            });
        }
        if request.role.is_reviewer() && request.ephemeral {
            refusals.push(Refusal::NotAllowed {
                action: "an ephemeral reviewer".to_string(),
            });
        }
        let name = request.name.trim();
        if name.is_empty() {
            refusals.push(Refusal::NotAllowed {
                action: "an unnamed agent".to_string(),
            });
        } else if self.taken_names.contains(name) {
            refusals.push(Refusal::NotAllowed {
                action: format!("the name `{name}` is already taken"),
            });
        }
        if !refusals.is_empty() {
            return AgentSpawnResult {
                accepted: false,
                agent_id: None,
                refusals,
            };
        }
        self.taken_names.insert(name.to_string());
        AgentSpawnResult {
            accepted: true,
            agent_id: Some(format!("apex-{}-{}", request.role.as_str(), name)),
            refusals,
        }
    }

    pub fn release_name(&mut self, name: &str) -> bool {
        self.taken_names.remove(name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcceptanceContract {
    pub conditions: Vec<String>,
    pub automated_checks: Vec<String>,
}

impl Default for AcceptanceContract {
    fn default() -> Self {
        Self {
            conditions: vec!["the work matches what was asked".to_string()],
            automated_checks: vec!["compile".to_string(), "tests".to_string()],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcceptanceDecision {
    pub accepted: bool,
    pub reason: String,
    pub unmet: Vec<String>,
}

pub fn auto_accept(
    contract: &AcceptanceContract,
    report: &BTreeMap<String, bool>,
) -> AcceptanceDecision {
    let mut unmet = Vec::new();
    for condition in &contract.conditions {
        if !report.get(condition).map(|passed| *passed).unwrap_or(false) {
            unmet.push(condition.clone());
        }
    }
    for check in &contract.automated_checks {
        if !report.get(check).map(|passed| *passed).unwrap_or(false) {
            unmet.push(check.clone());
        }
    }
    if unmet.is_empty() {
        AcceptanceDecision {
            accepted: true,
            reason: "every condition and every check was met".to_string(),
            unmet,
        }
    } else {
        AcceptanceDecision {
            accepted: false,
            reason: format!("{} condition(s) were not met", unmet.len()),
            unmet,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StrategyKind {
    Solo,
    Parallel,
    Reviewed,
}

impl StrategyKind {
    pub fn as_str(self) -> &'static str {
        match self {
            StrategyKind::Solo => "solo",
            StrategyKind::Parallel => "parallel",
            StrategyKind::Reviewed => "reviewed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanStep {
    pub action: String,
    pub role: ApexAgentRole,
    pub gated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecutionPlan {
    pub strategy: StrategyKind,
    pub steps: Vec<PlanStep>,
}

pub fn resolve_strategy(
    goal: &str,
    independent_parts: usize,
    review_required: bool,
) -> ExecutionPlan {
    let strategy = if review_required {
        StrategyKind::Reviewed
    } else if independent_parts > 1 {
        StrategyKind::Parallel
    } else {
        StrategyKind::Solo
    };
    let mut steps = Vec::new();
    match strategy {
        StrategyKind::Solo => steps.push(PlanStep {
            action: goal.trim().to_string(),
            role: ApexAgentRole::Worker,
            gated: false,
        }),
        StrategyKind::Parallel => {
            steps.push(PlanStep {
                action: "split the goal".to_string(),
                role: ApexAgentRole::Planner,
                gated: false,
            });
            for index in 0..independent_parts {
                steps.push(PlanStep {
                    action: format!("run part {index} of {independent_parts}"),
                    role: ApexAgentRole::Worker,
                    gated: false,
                });
            }
            steps.push(PlanStep {
                action: "join the parts".to_string(),
                role: ApexAgentRole::Reviewer,
                gated: true,
            });
        }
        StrategyKind::Reviewed => {
            steps.push(PlanStep {
                action: goal.trim().to_string(),
                role: ApexAgentRole::Worker,
                gated: false,
            });
            steps.push(PlanStep {
                action: "review the outcome".to_string(),
                role: ApexAgentRole::Reviewer,
                gated: true,
            });
        }
    }
    ExecutionPlan { strategy, steps }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_emergency_stop_stops_everything() {
        let contract = AutonomyContract::default();
        let cycle = decide(
            &contract,
            true,
            &[],
            &[DecisionCandidate {
                action: "record".into(),
                subject: "s".into(),
                rationale: "nothing".into(),
                approved: false,
            }],
        );
        assert!(!cycle.ran);
        assert!(cycle.decisions.is_empty());
        assert_eq!(cycle.refusals, vec![Refusal::EmergencyStop]);
    }

    #[test]
    fn a_terminal_subject_is_refused_but_the_cycle_runs_on() {
        let contract = AutonomyContract::default();
        let subjects = vec![SubjectState {
            id: "t".into(),
            state: "cancelled".into(),
        }];
        let candidates = vec![
            DecisionCandidate {
                action: "record".into(),
                subject: "t".into(),
                rationale: "nothing".into(),
                approved: false,
            },
            DecisionCandidate {
                action: "record".into(),
                subject: "alive".into(),
                rationale: "nothing".into(),
                approved: false,
            },
        ];
        let cycle = decide(&contract, false, &subjects, &candidates);
        assert_eq!(cycle.decisions.len(), 1);
        assert!(matches!(
            cycle.refusals.first(),
            Some(Refusal::TerminalState { .. })
        ));
    }

    #[test]
    fn an_action_that_is_not_on_the_allowlist_is_refused() {
        let contract = AutonomyContract::default();
        let cycle = decide(
            &contract,
            false,
            &[],
            &[DecisionCandidate {
                action: "delete_everything".into(),
                subject: "s".into(),
                rationale: "nothing".into(),
                approved: false,
            }],
        );
        assert!(cycle.decisions.is_empty());
        assert!(matches!(
            cycle.refusals.first(),
            Some(Refusal::NotAllowed { .. })
        ));
    }

    #[test]
    fn an_action_that_needs_an_approval_waits() {
        let mut contract = AutonomyContract::default();
        contract.require_approval.insert("delegate".into());
        let cycle = decide(
            &contract,
            false,
            &[],
            &[DecisionCandidate {
                action: "delegate".into(),
                subject: "s".into(),
                rationale: "nothing".into(),
                approved: false,
            }],
        );
        assert!(cycle.decisions[0].awaiting_approval);
        assert!(matches!(
            cycle.refusals.first(),
            Some(Refusal::ApprovalRequired { .. })
        ));
    }

    #[test]
    fn the_cycle_is_bounded() {
        let contract = AutonomyContract {
            max_decisions_per_cycle: 2,
            ..AutonomyContract::default()
        };
        let candidates: Vec<DecisionCandidate> = (0..5)
            .map(|index| DecisionCandidate {
                action: "record".into(),
                subject: format!("s{index}"),
                rationale: "nothing".into(),
                approved: false,
            })
            .collect();
        let cycle = decide(&contract, false, &[], &candidates);
        assert_eq!(cycle.decisions.len(), 2);
        assert!(matches!(
            cycle.refusals.last(),
            Some(Refusal::BudgetExhausted { .. })
        ));
    }

    #[test]
    fn the_status_projection_is_read_only() {
        let mut plane = ControlPlane::default();
        plane.engage_emergency_stop();
        let status = plane.status();
        assert!(status.emergency_stopped);
        assert!(status.held_locks.is_empty());
    }

    #[test]
    fn a_lock_is_exclusive_and_expires() {
        let mut locks = LockRegistry::new();
        assert!(locks.acquire("decide", "executive-1", 100, 1_000).is_ok());
        assert!(matches!(
            locks.acquire("decide", "executive-2", 100, 1_099),
            Err(Refusal::LockHeld { .. })
        ));
        assert!(locks.acquire("decide", "executive-1", 100, 1_099).is_ok());
        assert!(locks.entry("decide", 1_300).is_none());
    }

    #[test]
    fn only_the_holder_may_release_a_lock() {
        let mut locks = LockRegistry::new();
        let _ = locks.acquire("decide", "executive-1", 1_000, 0);
        assert!(!locks.release("decide", "executive-2"));
        assert!(locks.release("decide", "executive-1"));
    }

    #[test]
    fn a_worker_needs_an_isolated_workspace() {
        let mut factory = AgentFactory::new();
        let result = factory.spawn(
            &AgentSpawnRequest {
                role: ApexAgentRole::Worker,
                ephemeral: true,
                isolated_workspace: false,
                name: "w".into(),
            },
            false,
        );
        assert!(!result.accepted);
        assert!(result
            .refusals
            .iter()
            .any(|refusal| refusal.as_str() == "not_allowed"));
    }

    #[test]
    fn a_reviewer_is_never_ephemeral() {
        let mut factory = AgentFactory::new();
        let result = factory.spawn(
            &AgentSpawnRequest {
                role: ApexAgentRole::Reviewer,
                ephemeral: true,
                isolated_workspace: true,
                name: "r".into(),
            },
            false,
        );
        assert!(!result.accepted);
    }

    #[test]
    fn a_spawned_agent_takes_its_name() {
        let mut factory = AgentFactory::new();
        let first = factory.spawn(
            &AgentSpawnRequest {
                role: ApexAgentRole::Observer,
                ephemeral: false,
                isolated_workspace: false,
                name: "eyes".into(),
            },
            false,
        );
        assert!(first.accepted);
        let second = factory.spawn(
            &AgentSpawnRequest {
                role: ApexAgentRole::Observer,
                ephemeral: false,
                isolated_workspace: false,
                name: "eyes".into(),
            },
            false,
        );
        assert!(!second.accepted);
        assert!(factory.release_name("eyes"));
        assert!(
            factory
                .spawn(
                    &AgentSpawnRequest {
                        role: ApexAgentRole::Observer,
                        ephemeral: false,
                        isolated_workspace: false,
                        name: "eyes".into(),
                    },
                    false,
                )
                .accepted
        );
    }

    #[test]
    fn the_factory_refuses_to_spawn_during_an_emergency_stop() {
        let mut factory = AgentFactory::new();
        let result = factory.spawn(
            &AgentSpawnRequest {
                role: ApexAgentRole::Worker,
                ephemeral: false,
                isolated_workspace: true,
                name: "w".into(),
            },
            true,
        );
        assert!(!result.accepted);
        assert_eq!(result.refusals[0].as_str(), "emergency_stop");
    }

    #[test]
    fn the_gate_accepts_met_contracts_and_refuses_the_rest() {
        let contract = AcceptanceContract::default();
        let mut report = BTreeMap::new();
        report.insert("the work matches what was asked".to_string(), true);
        report.insert("compile".to_string(), true);
        report.insert("tests".to_string(), true);
        assert!(auto_accept(&contract, &report).accepted);

        report.insert("tests".to_string(), false);
        let decision = auto_accept(&contract, &report);
        assert!(!decision.accepted);
        assert!(decision.unmet.contains(&"tests".to_string()));
    }

    #[test]
    fn a_goal_with_review_conditions_is_executed_reviewed() {
        let plan = resolve_strategy("ship the change", 1, true);
        assert_eq!(plan.strategy, StrategyKind::Reviewed);
        assert!(plan.steps.last().unwrap().gated);
        assert!(plan
            .steps
            .iter()
            .any(|step| step.role == ApexAgentRole::Reviewer));
    }

    #[test]
    fn a_goal_with_independent_parts_is_executed_in_parallel() {
        let plan = resolve_strategy("ship the change", 3, false);
        assert_eq!(plan.strategy, StrategyKind::Parallel);
        assert_eq!(plan.steps.len(), 5);
    }

    #[test]
    fn a_plain_goal_is_executed_solo() {
        let plan = resolve_strategy("write the note", 1, false);
        assert_eq!(plan.strategy, StrategyKind::Solo);
        assert_eq!(plan.steps.len(), 1);
    }

    #[test]
    fn the_roles_their_limits() {
        assert_eq!(ApexAgentRole::Executive.delegation_limit(), 4);
        assert_eq!(ApexAgentRole::Reviewer.delegation_limit(), 0);
        assert!(ApexAgentRole::Worker.requires_isolated_workspace());
        assert!(!ApexAgentRole::Observer.requires_isolated_workspace());
        assert!(ApexAgentRole::Reviewer.is_reviewer());
    }

    pub fn get_mode() -> &'static str {
        "off"
    }
}
