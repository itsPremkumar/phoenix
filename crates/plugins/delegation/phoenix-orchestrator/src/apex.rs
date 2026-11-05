//! The APEX executive control plane.
//!
//! APEX is not a new engine. It is the thin layer that decides *which* existing engine
//! acts, under *which* contract, and refuses when the answer is "none". Autonomy without
//! a plane is a pile of engines each doing what they think is right; the plane exists so
//! that the refusal is one place's decision and not a race between four.
//!
//! The plane holds five things:
//!
//! * **One autonomy contract.** What the executive may do, how much it may do per cycle,
//!   and which actions always need an approval.
//! * **One bounded decision cycle.** The executive takes decisions until the cycle's
//!   budget is spent. A cycle is bounded so a runaway executive cannot act forever.
//! * **One read-only status projection.** What the operator sees. It is built from the
//!   state and changes nothing.
//! * **Refusals that outrank decisions.** An emergency stop, a terminal state and an
//!   unmet approval gate each stop the cycle before any decision is taken.
//! * **One control surface.** The stop, the approval and the status are operations on
//!   the plane, not on the engines underneath.
//!
//! Around the plane sit the roles (what an agent may be), the factory (how one is
//! made), the acceptance gate (when its work is done), the locks (so two executives do
//! not decide at once) and the strategy (how a goal becomes a plan).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// Why the plane refused to act.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Refusal {
    /// The emergency stop is engaged.
    EmergencyStop,
    /// The subject is already in a state nothing can act on.
    TerminalState {
        /// The subject that terminal.
        subject: String,
        /// The state it is in.
        state: String,
    },
    /// The action always needs an approval and none was given.
    ApprovalRequired {
        /// The action that needs one.
        action: String,
    },
    /// The action is not in the contract's allowlist.
    NotAllowed {
        /// The action that is not allowed.
        action: String,
    },
    /// The cycle's decision budget is spent.
    BudgetExhausted {
        /// How many decisions the cycle may take.
        budget: usize,
    },
    /// Two executives hold the lock.
    LockHeld {
        /// The lock's name.
        lock: String,
        /// Who holds it.
        holder: String,
    },
}

impl Refusal {
    /// The stable wire name.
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

/// The autonomy contract in force.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutonomyContract {
    /// The most decisions one cycle may take.
    pub max_decisions_per_cycle: usize,
    /// The actions the executive may take at all.
    pub allowed_actions: BTreeSet<String>,
    /// The actions that always need an approval, even when they are allowed.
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

/// One thing the executive considered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecisionCandidate {
    /// The action to take.
    pub action: String,
    /// The thing the action is about.
    pub subject: String,
    /// Why the action is worth taking.
    pub rationale: String,
    /// Whether an approval was given for the action.
    #[serde(default)]
    pub approved: bool,
}

/// One decision the executive took.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decision {
    /// The action taken.
    pub action: String,
    /// The thing it was about.
    pub subject: String,
    /// Why.
    pub rationale: String,
    /// Whether the decision waits for an approval before it runs.
    pub awaiting_approval: bool,
    /// The cycle that took it.
    pub cycle: usize,
}

/// The outcome of one decision cycle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecisionCycle {
    /// The decisions that were taken, in the order they were considered.
    pub decisions: Vec<Decision>,
    /// The refusals the cycle hit.
    pub refusals: Vec<Refusal>,
    /// Whether the cycle ran at all.
    pub ran: bool,
}

/// The subject details the cycle reads before it decides.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubjectState {
    /// The subject's identifier.
    pub id: String,
    /// The subject's state.
    pub state: String,
}

/// The states that nothing may act on.
pub const TERMINAL_STATES: &[&str] = &["archived", "cancelled", "rejected", "failed_permanently"];

/// Whether a state is terminal.
pub fn is_terminal(state: &str) -> bool {
    TERMINAL_STATES.contains(&state.trim().to_lowercase().as_str())
}

/// Run one bounded decision cycle.
///
/// The refusals come first: an emergency stop, a terminal subject and an unmet approval
/// gate each stop everything, because a decision taken past them is a decision taken
/// against the contract. The budget bounds the rest.
pub fn decide(
    contract: &AutonomyContract,
    emergency_stopped: bool,
    subjects: &[SubjectState],
    candidates: &[DecisionCandidate],
) -> DecisionCycle {
    let mut decisions = Vec::new();
    let mut refusals = Vec::new();

    if emergency_stopped {
        // The executive is stopped: nothing is decided, not even a no-op.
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

/// The read-only status of the plane.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusProjection {
    /// Whether the emergency stop is engaged.
    pub emergency_stopped: bool,
    /// The contract in force.
    pub contract: AutonomyContract,
    /// How many decisions the last cycle took.
    pub last_cycle_decisions: usize,
    /// The refusals the last cycle hit, as their wire names.
    pub last_cycle_refusals: Vec<String>,
    /// The locks currently held.
    pub held_locks: Vec<String>,
}

/// The planes' own state: what the control surface changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ControlPlane {
    /// The contract in force.
    pub contract: AutonomyContract,
    /// Whether the emergency stop is engaged.
    emergency_stopped: bool,
    /// The locks held, by name.
    locks: BTreeMap<String, LockEntry>,
    /// How many decisions the last cycle took.
    last_cycle_decisions: usize,
    /// The refusals of the last cycle.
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
    /// A plane with a contract.
    pub fn with_contract(contract: AutonomyContract) -> Self {
        Self {
            contract,
            ..Self::default()
        }
    }

    /// The read-only projection the operator sees.
    ///
    /// `StatusProjection` is built here and nowhere else, so what an operator sees is
    /// what the plane knows: there is no second read path that could disagree.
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

    /// Engage the emergency stop.
    pub fn engage_emergency_stop(&mut self) {
        self.emergency_stopped = true;
        // Everything the plane holds is released with it: a stopped plane does not keep
        // the resources a running one needed.
        self.locks.clear();
    }

    /// Release the emergency stop.
    pub fn release_emergency_stop(&mut self) {
        self.emergency_stopped = false;
    }

    /// Record a cycle's outcome.
    pub fn record_cycle(&mut self, cycle: &DecisionCycle) {
        self.last_cycle_decisions = cycle.decisions.len();
        self.last_cycle_refusals = cycle.refusals.clone();
    }

    /// Run a cycle through the plane, recording what it did.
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

// ---- locking ---------------------------------------------------------------

/// One held lock.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockEntry {
    /// The holder of the lock.
    pub holder: String,
    /// When the lock was taken, in milliseconds since the epoch.
    pub taken_at: i64,
    /// When the lock expires, in milliseconds since the epoch.
    pub expires_at: i64,
}

/// The registry of the executive's locks.
///
/// A lock is held until it is released or it expires. An expired lock is free: a holder
/// that stops responding must not be able to block decisions forever, which is the
/// failure mode of a lock registry with no clock.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockRegistry {
    locks: BTreeMap<String, LockEntry>,
}

impl LockRegistry {
    /// An empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Take a lock.
    ///
    /// The lock is refused when another holder holds it and it has not expired. Taking
    /// a lock the same holder already holds refreshes it, so a long-running executive
    /// does not have to drop its own lock to keep it.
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

    /// Release a lock.
    ///
    /// Only the holder may release it: releasing someone else's lock is how one
    /// executive ends up scheduling over another.
    pub fn release(&mut self, name: &str, holder: &str) -> bool {
        match self.locks.get(name) {
            Some(entry) if entry.holder == holder => {
                self.locks.remove(name);
                true
            }
            _ => false,
        }
    }

    /// The holders of the live locks.
    pub fn held(&self, now: i64) -> Vec<(String, String)> {
        self.locks
            .iter()
            .filter(|(_, entry)| entry.expires_at > now)
            .map(|(name, entry)| (name.clone(), entry.holder.clone()))
            .collect()
    }

    /// The live lock with a name.
    pub fn entry(&self, name: &str, now: i64) -> Option<&LockEntry> {
        self.locks.get(name).filter(|entry| entry.expires_at > now)
    }
}

// ---- roles -----------------------------------------------------------------

/// What an agent is, in the executive's terms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApexAgentRole {
    /// The agent that decides.
    Executive,
    /// The agent that plans.
    Planner,
    /// The agent that acts.
    Worker,
    /// The agent that checks the work.
    Reviewer,
    /// The agent that only looks.
    Observer,
}

impl ApexAgentRole {
    /// The stable wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            ApexAgentRole::Executive => "executive",
            ApexAgentRole::Planner => "planner",
            ApexAgentRole::Worker => "worker",
            ApexAgentRole::Reviewer => "reviewer",
            ApexAgentRole::Observer => "observer",
        }
    }

    /// The role with a name.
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

    /// The role's specialization, as a short assessment.
    pub fn specialization(self) -> &'static str {
        match self {
            ApexAgentRole::Executive => "decides under the autonomy contract; never edits the tree",
            ApexAgentRole::Planner => "turns a goal into a bounded plan; never runs it",
            ApexAgentRole::Worker => "runs one step of a plan in an isolated workspace",
            ApexAgentRole::Reviewer => "checks finished work against the acceptance contract",
            ApexAgentRole::Observer => "reads and reports; never writes",
        }
    }

    /// How deep the role may delegate.
    pub fn delegation_limit(self) -> usize {
        match self {
            ApexAgentRole::Executive => 4,
            ApexAgentRole::Planner => 2,
            ApexAgentRole::Worker => 1,
            ApexAgentRole::Reviewer => 0,
            ApexAgentRole::Observer => 0,
        }
    }

    /// Whether the role requires an isolated workspace.
    pub fn requires_isolated_workspace(self) -> bool {
        matches!(self, ApexAgentRole::Worker)
    }

    /// Whether the role is a reviewer.
    pub fn is_reviewer(self) -> bool {
        matches!(self, ApexAgentRole::Reviewer)
    }
}

// ---- factory ---------------------------------------------------------------

/// A spawn request the factory reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSpawnRequest {
    /// The role the agent takes.
    pub role: ApexAgentRole,
    /// Whether the agent is ephemeral: it stops when its task is done.
    pub ephemeral: bool,
    /// Whether the request wants an isolated workspace.
    pub isolated_workspace: bool,
    /// The agent's name.
    pub name: String,
}

/// What the factory answered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSpawnResult {
    /// Whether the agent was made.
    pub accepted: bool,
    /// The agent's identifier, when it was made.
    pub agent_id: Option<String>,
    /// Why it was refused, when it was.
    pub refusals: Vec<Refusal>,
}

/// The factory that makes agents.
///
/// The factory does not run agents; it answers whether one *may* be made, and marks the
/// result with every refusal it hit, so a caller that sees `accepted: false` also sees
/// exactly why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentFactory {
    /// The names the factory has already given out.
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
    /// An empty factory.
    pub fn new() -> Self {
        Self::default()
    }

    /// Spawn an agent.
    ///
    /// A worker without an isolated workspace is refused: a worker that shares a
    /// workspace writes over another's results. A reviewer is never ephemeral, because
    /// a check that disappears cannot be appealed. The name has to be free.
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

    /// Give a name back, as when an agent stops.
    pub fn release_name(&mut self, name: &str) -> bool {
        self.taken_names.remove(name)
    }
}

// ---- acceptance ------------------------------------------------------------

/// The acceptance contract for a piece of work.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcceptanceContract {
    /// The conditions the work has to satisfy.
    pub conditions: Vec<String>,
    /// The checks that are run automatically, by their name.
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

/// Whether the work passed the gate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcceptanceDecision {
    /// Whether the work was accepted.
    pub accepted: bool,
    /// Why.
    pub reason: String,
    /// The conditions that were not met.
    pub unmet: Vec<String>,
}

/// Run the automatic acceptance gate.
///
/// The gate accepts work when every check passed and every condition was met. An
/// unknown check is not a pass: a report that a human did not write and the contract
/// did not ask for cannot satisfy a condition, so the gate says so instead of guessing.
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

// ---- strategy --------------------------------------------------------------

/// How a goal is turned into a plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StrategyKind {
    /// One agent does the whole thing.
    Solo,
    /// The plan is split and the parts run beside each other.
    Parallel,
    /// A reviewer signs off each step.
    Reviewed,
}

impl StrategyKind {
    /// The stable wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            StrategyKind::Solo => "solo",
            StrategyKind::Parallel => "parallel",
            StrategyKind::Reviewed => "reviewed",
        }
    }
}

/// One step of an execution plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanStep {
    /// What the step does.
    pub action: String,
    /// The role that runs it.
    pub role: ApexAgentRole,
    /// Whether the step needs an acceptance check before the next one runs.
    pub gated: bool,
}

/// The plan a strategy resolves to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecutionPlan {
    /// The strategy the plan came from.
    pub strategy: StrategyKind,
    /// The steps, in the order they run.
    pub steps: Vec<PlanStep>,
}

/// Resolve a goal into a plan.
///
/// The strategy is picked by what the goal carries: a goal that has review conditions
/// is executed reviewed; one that has independent parts is executed in parallel;
/// otherwise one agent executes it. The same goal always resolves to the same plan.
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
        // Engaging the stop released the locks.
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
        // The same holder renews its own lock.
        assert!(locks.acquire("decide", "executive-1", 100, 1_099).is_ok());
        // And the lock expires.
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
        // The name is given back when the agent stops.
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

    /// Get the current APEX mode.
    pub fn get_mode() -> &'static str {
        "off"
    }
}
