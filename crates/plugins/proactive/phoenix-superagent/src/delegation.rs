//! E5 Delegation Ladder — subagent → swarm → council review for big tickets
//! (plan §5.E E5).
//!
//! The ladder is a **pure planner** plus thin execution adapters over the
//! existing delegation crates' public services:
//!
//! | Rung | Service | Superagent state owned |
//! |---|---|---|
//! | [`DelegationDecision::Subagent`] | `phoenix-subagents`' [`phoenix_subagents::SubagentRuntime::spawn`] (bounded child runs) | none |
//! | [`DelegationDecision::Swarm`] | `phoenix-swarm`'s [`phoenix_swarm::PlanningService`] (`decompose` + `propose`: a bounded worker decomposition persisted in the swarm's store, leases and execution remain the swarm's) | none |
//! | [`DelegationDecision::CouncilReview`] | `phoenix-workforce`'s [`phoenix_workforce::CouncilRegistry::submit_case`] (a specialist council case; the deliberation is the workforce's) | none |
//!
//! The V1 boundary holds: the superagent owns **no** run, lease or roster
//! records — it requests the rung's service and records only the request's
//! outcome in its own logs/notices.
//!
//! # Degradation is explicit and safe
//!
//! Every rung needs a host-provided handle ([`DelegationHandles`]); the fields
//! default to `None` via the `with_*` builders. Without a handle the rung
//! **degrades to [`DelegationDecision::SelfRun`]** with a documented log line
//! and [`DelegationExecution::SelfRun`] — the caller proceeds exactly as
//! before, so existing construction sites compile and behave unchanged.
//! A rung whose handle is wired but refuses (spawn rejected, plan invalid)
//! also degrades, carrying the service's reason.

use std::sync::{Arc, Mutex};

use chrono::Utc;
use tracing::{info, warn};

// ---------------------------------------------------------------------------
// The pure planner (documented thresholds, unit-tested)
// ---------------------------------------------------------------------------

/// Scope at or below which the ticket still self-runs (chars).
pub const SELF_RUN_SCOPE_CHARS: usize = 20_000;
/// Scope at or below which one bounded subagent rung suffices (chars).
pub const SUBAGENT_SCOPE_CHARS: usize = 60_000;
/// Scope chars per swarm worker above the subagent rung (sizing rule).
pub const SWARM_SCOPE_CHARS_PER_WORKER: usize = 25_000;
/// The swarm rung's minimum worker count.
pub const MIN_SWARM_WORKERS: usize = 2;
/// The swarm rung's maximum worker count.
pub const MAX_SWARM_WORKERS: usize = 8;
/// The subagent rung's bounded child count (plan: "bounded child runs").
pub const SUBAGENT_MAX_CHILDREN: usize = 4;
/// The council review's specialist count.
pub const COUNCIL_REVIEWERS: usize = 3;
/// Turns beyond which SelfRun is considered spinning and the ladder escalates
/// even a small scope to the subagent rung.
pub const SELF_RUN_MAX_TURNS: u32 = 8;
/// Percent of budget below which SelfRun is refused (the run must leave
/// headroom for the delegated work to finish).
pub const SELF_RUN_MIN_BUDGET_PERCENT: u64 = 25;

/// The delegation ladder's verdict for one ticket (plan §5.E E5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DelegationDecision {
    /// Run in this process as before (the default when nothing escalates).
    SelfRun,
    /// Decompose into bounded child runs via `phoenix-subagents`.
    Subagent {
        /// Maximum concurrent children the decomposition may run.
        max_children: usize,
    },
    /// Heavy parallel work via `phoenix-swarm` (fenced leases, blackboard).
    Swarm {
        /// Requested worker count (sized from scope, clamped 2–8).
        workers: usize,
    },
    /// The budget is spent (or the output needs review): submit the work so
    /// far to a workforce council instead of running further autonomously.
    CouncilReview {
        /// How many specialists the council case requests.
        reviewers: usize,
    },
}

/// The pure ladder planner.
///
/// * `ticket_scope_chars` — the ticket's assessment scope size (mandate scope
///   + request text).
/// * `budget_remaining` — percent (0–100) of the mandate's budget still
///   available; `0` means exceeded. The launch path derives it from the
///   canonical runtime usage and the mandate caps; callers without a usage
///   read model pass 100 (healthy).
/// * `turns_used` — model turns already consumed on the ticket.
///
/// Ladder (first match wins, thresholds documented above):
/// 1. `budget_remaining == 0` → [`DelegationDecision::CouncilReview`] — a
///    spent budget may not launch more autonomous work; the output goes to
///    review.
/// 2. scope ≤ `SELF_RUN_SCOPE_CHARS`, turns < `SELF_RUN_MAX_TURNS`, and
///    budget ≥ `SELF_RUN_MIN_BUDGET_PERCENT` → [`DelegationDecision::SelfRun`].
/// 3. scope ≤ `SUBAGENT_SCOPE_CHARS` → [`DelegationDecision::Subagent`] with
///    `SUBAGENT_MAX_CHILDREN` (also covers a small scope that already burned
///    too many self-run turns — spinning on SelfRun is the failure mode the
///    ladder exists to break).
/// 4. otherwise → [`DelegationDecision::Swarm`], sized
///    `clamp(scope / SWARM_SCOPE_CHARS_PER_WORKER, 2, 8)`.
pub fn plan(
    ticket_scope_chars: usize,
    budget_remaining: u64,
    turns_used: u32,
) -> DelegationDecision {
    if budget_remaining == 0 {
        return DelegationDecision::CouncilReview {
            reviewers: COUNCIL_REVIEWERS,
        };
    }
    if ticket_scope_chars <= SELF_RUN_SCOPE_CHARS
        && turns_used < SELF_RUN_MAX_TURNS
        && budget_remaining >= SELF_RUN_MIN_BUDGET_PERCENT
    {
        return DelegationDecision::SelfRun;
    }
    if ticket_scope_chars <= SUBAGENT_SCOPE_CHARS {
        return DelegationDecision::Subagent {
            max_children: SUBAGENT_MAX_CHILDREN,
        };
    }
    DelegationDecision::Swarm {
        workers: (ticket_scope_chars / SWARM_SCOPE_CHARS_PER_WORKER)
            .clamp(MIN_SWARM_WORKERS, MAX_SWARM_WORKERS),
    }
}

// ---------------------------------------------------------------------------
// Execution handles (Option fields, with_* builders, None = degraded SelfRun)
// ---------------------------------------------------------------------------

/// The swarm rung's handles: a store + config pair from which a
/// [`phoenix_swarm::PlanningService`] is built per request (both are cheap
/// shared handles).
#[derive(Clone)]
pub struct SwarmHandles {
    /// The swarm store the decomposition persists into (the swarm plugin's
    /// store; the superagent never reads it back).
    pub store: Arc<dyn phoenix_swarm::SwarmStore>,
    /// The swarm's configuration (task limits, lease TTLs).
    pub config: phoenix_swarm::SwarmConfig,
}

/// The host-provided delegation handles. Every field defaults to `None`; a
/// `None` handle degrades its rung to [`DelegationDecision::SelfRun`] with a
/// documented log, keeping every existing construction site compiling and
/// behaving unchanged.
#[derive(Clone, Default)]
pub struct DelegationHandles {
    subagents: Option<Arc<phoenix_subagents::SubagentRuntime>>,
    swarm: Option<Arc<SwarmHandles>>,
    council: Option<Arc<Mutex<phoenix_workforce::CouncilRegistry>>>,
}

impl DelegationHandles {
    /// All rungs degraded (no handles): the ladder always self-runs.
    pub fn new() -> Self {
        Self::default()
    }

    /// Wire the subagent rung (a constructed `phoenix-subagents` runtime).
    pub fn with_subagents(mut self, runtime: Arc<phoenix_subagents::SubagentRuntime>) -> Self {
        self.subagents = Some(runtime);
        self
    }

    /// Wire the swarm rung (store + config; the planning service is built
    /// over them per request).
    pub fn with_swarm(mut self, swarm: SwarmHandles) -> Self {
        self.swarm = Some(Arc::new(swarm));
        self
    }

    /// Wire the council rung (the workforce registry council cases submit to).
    pub fn with_council(mut self, council: Arc<Mutex<phoenix_workforce::CouncilRegistry>>) -> Self {
        self.council = Some(council);
        self
    }

    /// The wired subagent runtime, when any.
    pub fn subagents(&self) -> Option<&Arc<phoenix_subagents::SubagentRuntime>> {
        self.subagents.as_ref()
    }

    /// The wired swarm handles, when any.
    pub fn swarm(&self) -> Option<&Arc<SwarmHandles>> {
        self.swarm.as_ref()
    }

    /// The wired council registry, when any.
    pub fn council(&self) -> Option<&Arc<Mutex<phoenix_workforce::CouncilRegistry>>> {
        self.council.as_ref()
    }

    /// Whether every rung is degraded.
    pub fn all_degraded(&self) -> bool {
        self.subagents.is_none() && self.swarm.is_none() && self.council.is_none()
    }
}

/// What one ladder consultation did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DelegationExecution {
    /// Nothing delegated: run in-process (the historical behavior — also the
    /// degraded outcome of every rung without its handle).
    SelfRun,
    /// A rung's service accepted the work; the run's state lives in the
    /// rung's own store (V1 boundary — the superagent owns no run records).
    Delegated {
        /// Which rung took the work (`"subagent"` / `"swarm"` / `"council"`).
        rung: &'static str,
        /// The run/plan/case id the service returned.
        run_id: String,
    },
    /// The ticket was already delegated (the durable per-ticket marker is
    /// present): no second run is spawned. The recorded run id is carried so
    /// callers (resume, crash recovery) return the same answer as the
    /// original delegation.
    AlreadyDelegated {
        /// The run id recorded in the delegation marker.
        run_id: String,
    },
    /// The rung's handle was wired but the service refused; the caller falls
    /// back to SelfRun and the reason is logged.
    Degraded {
        /// Which rung refused.
        rung: &'static str,
        /// The service's reason, verbatim.
        reason: String,
    },
}

impl DelegationHandles {
    /// Execute a planner decision through the wired handles. Never fails:
    /// every failure path degrades to a documented `SelfRun` / `Degraded`.
    pub async fn execute(
        &self,
        decision: &DelegationDecision,
        ticket_id: &str,
        goal: &str,
        context: &str,
    ) -> DelegationExecution {
        match decision {
            DelegationDecision::SelfRun => DelegationExecution::SelfRun,
            DelegationDecision::Subagent { .. } => {
                self.execute_subagent(ticket_id, goal, context).await
            }
            DelegationDecision::Swarm { workers } => {
                self.execute_swarm(ticket_id, goal, *workers).await
            }
            DelegationDecision::CouncilReview { reviewers } => {
                self.execute_council(ticket_id, goal, *reviewers)
            }
        }
    }

    async fn execute_subagent(
        &self,
        ticket_id: &str,
        goal: &str,
        context: &str,
    ) -> DelegationExecution {
        let Some(runtime) = &self.subagents else {
            info!(
                ticket_id = %ticket_id,
                "delegation ladder: no subagent runtime handle wired; degrading to SelfRun"
            );
            return DelegationExecution::SelfRun;
        };
        let mut metadata = std::collections::BTreeMap::new();
        metadata.insert(
            "ticket_id".to_string(),
            serde_json::Value::String(ticket_id.to_string()),
        );
        let request = phoenix_subagents::SpawnRequest {
            goal: goal.to_string(),
            context: context.to_string(),
            group: Some(format!("superagent:{ticket_id}")),
            metadata,
            ..phoenix_subagents::SpawnRequest::default()
        };
        match runtime.spawn(request).await {
            Ok(handle) => DelegationExecution::Delegated {
                rung: "subagent",
                run_id: handle.run_id.to_string(),
            },
            Err(error) => DelegationExecution::Degraded {
                rung: "subagent",
                reason: error.to_string(),
            },
        }
    }

    async fn execute_swarm(
        &self,
        ticket_id: &str,
        goal: &str,
        workers: usize,
    ) -> DelegationExecution {
        let Some(swarm) = &self.swarm else {
            info!(
                ticket_id = %ticket_id,
                "delegation ladder: no swarm handles wired; degrading to SelfRun"
            );
            return DelegationExecution::SelfRun;
        };
        let planning = phoenix_swarm::PlanningService::new(
            swarm.store.clone(),
            Arc::new(swarm.config.clone()),
        );
        let swarm_id = format!("superagent-{ticket_id}");
        let proposal = planning.decompose(
            &swarm_id,
            "superagent",
            &format!("ticket:{ticket_id}"),
            goal,
            workers.max(1) as u32,
        );
        match planning.propose(proposal, &Utc::now().to_rfc3339()).await {
            Ok(plan_id) => DelegationExecution::Delegated {
                rung: "swarm",
                run_id: plan_id,
            },
            Err(error) => DelegationExecution::Degraded {
                rung: "swarm",
                reason: error.to_string(),
            },
        }
    }

    fn execute_council(
        &self,
        ticket_id: &str,
        goal: &str,
        reviewers: usize,
    ) -> DelegationExecution {
        let Some(council) = &self.council else {
            info!(
                ticket_id = %ticket_id,
                "delegation ladder: no council registry handle wired; degrading to SelfRun"
            );
            return DelegationExecution::SelfRun;
        };
        let specialists = (0..reviewers.max(1))
            .map(|index| format!("reviewer-{index}"))
            .collect();
        let case = match council.lock() {
            Ok(mut registry) => {
                registry.submit_case(&format!("ticket:{ticket_id}: {goal}"), specialists)
            }
            Err(_) => {
                warn!(ticket_id = %ticket_id, "council registry lock poisoned; degrading to SelfRun");
                return DelegationExecution::SelfRun;
            }
        };
        DelegationExecution::Delegated {
            rung: "council",
            run_id: case.case_id,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_subagents::{ClosureExecutor, SubagentRunStore, SubagentRuntime, SubagentsConfig};

    // ------------------------------------------------------------------
    // Planner thresholds (pure, documented)
    // ------------------------------------------------------------------

    #[test]
    fn small_scope_with_healthy_budget_self_runs() {
        assert_eq!(plan(100, 100, 0), DelegationDecision::SelfRun);
        assert_eq!(
            plan(SELF_RUN_SCOPE_CHARS, SELF_RUN_MIN_BUDGET_PERCENT, 0),
            DelegationDecision::SelfRun,
            "the threshold boundary is inclusive"
        );
    }

    #[test]
    fn an_exhausted_budget_goes_to_council_review() {
        assert_eq!(
            plan(10, 0, 0),
            DelegationDecision::CouncilReview {
                reviewers: COUNCIL_REVIEWERS
            },
            "budget exceeded: no further autonomous rung"
        );
        assert_eq!(
            plan(SUBAGENT_SCOPE_CHARS * 4, 0, 0),
            DelegationDecision::CouncilReview {
                reviewers: COUNCIL_REVIEWERS
            },
            "even a huge scope cannot outrun a spent budget"
        );
    }

    #[test]
    fn medium_scope_escalates_to_a_bounded_subagent_run() {
        assert_eq!(
            plan(SELF_RUN_SCOPE_CHARS + 1, 100, 0),
            DelegationDecision::Subagent {
                max_children: SUBAGENT_MAX_CHILDREN
            },
            "just past the self-run boundary"
        );
        assert_eq!(
            plan(SUBAGENT_SCOPE_CHARS, 10, 0),
            DelegationDecision::Subagent {
                max_children: SUBAGENT_MAX_CHILDREN
            },
            "the subagent boundary is inclusive"
        );
    }

    #[test]
    fn a_spun_self_run_escalates_even_when_small() {
        assert_eq!(
            plan(10, 100, SELF_RUN_MAX_TURNS),
            DelegationDecision::Subagent {
                max_children: SUBAGENT_MAX_CHILDREN
            },
            "a ticket that burned its self-run turns escalates"
        );
        assert_eq!(
            plan(10, SELF_RUN_MIN_BUDGET_PERCENT - 1, 0),
            DelegationDecision::Subagent {
                max_children: SUBAGENT_MAX_CHILDREN
            },
            "too little headroom for another self run"
        );
    }

    #[test]
    fn wide_scope_requests_a_sized_swarm() {
        let scope = SUBAGENT_SCOPE_CHARS + 1;
        assert_eq!(
            plan(scope, 100, 0),
            DelegationDecision::Swarm {
                workers: MIN_SWARM_WORKERS
            },
            "just past the subagent boundary: the minimum swarm"
        );
        assert_eq!(
            plan(SWARM_SCOPE_CHARS_PER_WORKER * 6, 100, 0),
            DelegationDecision::Swarm { workers: 6 },
            "workers size with scope"
        );
        assert_eq!(
            plan(usize::MAX, 100, 0),
            DelegationDecision::Swarm {
                workers: MAX_SWARM_WORKERS
            },
            "workers clamp at the ceiling"
        );
    }

    // ------------------------------------------------------------------
    // Degraded mode (no handles) and the fake-handle integration
    // ------------------------------------------------------------------

    #[tokio::test]
    async fn every_rung_degrades_to_selfrun_without_handles() {
        let handles = DelegationHandles::new();
        assert!(handles.all_degraded());
        assert_eq!(
            handles
                .execute(&DelegationDecision::SelfRun, "t1", "goal", "ctx")
                .await,
            DelegationExecution::SelfRun
        );
        assert_eq!(
            handles
                .execute(
                    &DelegationDecision::Subagent { max_children: 4 },
                    "t1",
                    "goal",
                    "ctx"
                )
                .await,
            DelegationExecution::SelfRun,
            "no subagent handle: degrade with a documented log"
        );
        assert_eq!(
            handles
                .execute(
                    &DelegationDecision::Swarm { workers: 4 },
                    "t1",
                    "goal",
                    "ctx"
                )
                .await,
            DelegationExecution::SelfRun
        );
        assert_eq!(
            handles
                .execute(
                    &DelegationDecision::CouncilReview { reviewers: 3 },
                    "t1",
                    "goal",
                    "ctx"
                )
                .await,
            DelegationExecution::SelfRun
        );
    }

    /// A fake delegation handle: a real `phoenix-subagents` runtime over an
    /// in-memory store and a closure executor — the integration shape the
    /// hosts use, with the executor stubbed. The store handle is returned so
    /// the test can assert on the rung's own records (the V1 boundary: the
    /// superagent holds none).
    fn fake_subagent_runtime() -> (
        Arc<SubagentRuntime>,
        Arc<phoenix_subagents::InMemorySubagentStore>,
    ) {
        let store = Arc::new(phoenix_subagents::InMemorySubagentStore::new());
        let runtime = SubagentRuntime::new(
            SubagentsConfig::default(),
            store.clone(),
            Arc::new(phoenix_subagents::InMemoryEventSink::new(256)),
            Arc::new(ClosureExecutor::new("fake", |ctx| {
                Box::pin(async move {
                    Ok(phoenix_subagents::ChildResult::simple(
                        &ctx.run_id,
                        format!("fake run of: {}", ctx.request.goal),
                    ))
                })
            })),
        )
        .expect("fake runtime builds");
        (runtime, store)
    }

    #[tokio::test]
    async fn a_wired_subagent_handle_delegates_the_bounded_child_run() {
        let (runtime, store) = fake_subagent_runtime();
        let handles = DelegationHandles::new().with_subagents(runtime);
        assert!(!handles.all_degraded());

        let execution = handles
            .execute(
                &DelegationDecision::Subagent {
                    max_children: SUBAGENT_MAX_CHILDREN,
                },
                "ticket-e5",
                "fix the flaky auth test",
                "mandate scope: rule:ci-fix",
            )
            .await;
        let run_id = match execution {
            DelegationExecution::Delegated { rung, run_id } => {
                assert_eq!(rung, "subagent");
                run_id
            }
            other => panic!("expected a delegated child run, got {other:?}"),
        };
        assert!(!run_id.is_empty());

        // The run lives in the runtime's own store (V1 boundary): the record
        // was persisted before execution and is the rung's, not the
        // superagent's.
        let record = store
            .get(&run_id)
            .await
            .expect("store read")
            .expect("the delegated child run is recorded in the subagent store");
        assert_eq!(record.goal, "fix the flaky auth test");
        assert_eq!(
            record
                .metadata
                .get("group")
                .and_then(|value| value.as_str()),
            Some("superagent:ticket-e5"),
            "the child's fan-out group carries the ticket correlation"
        );
        assert_eq!(
            record
                .spawn_request
                .expect("verbatim request")
                .metadata
                .get("ticket_id")
                .and_then(|value| value.as_str()),
            Some("ticket-e5"),
            "the request metadata carries the ticket id"
        );
    }

    #[tokio::test]
    async fn a_refusing_rung_degrades_with_the_service_reason() {
        // A well-formed runtime that refuses THIS request (fail closed — a
        // blank goal is refused by the spawn validation): the ladder
        // degrades instead of failing the launch.
        let (runtime, _store) = fake_subagent_runtime();
        let handles = DelegationHandles::new().with_subagents(runtime);

        let execution = handles
            .execute(
                &DelegationDecision::Subagent { max_children: 2 },
                "t-refused",
                " ",
                "ctx",
            )
            .await;
        match execution {
            DelegationExecution::Degraded { rung, reason } => {
                assert_eq!(rung, "subagent");
                assert!(!reason.is_empty(), "the service's reason is carried");
            }
            other => panic!("expected a degradation, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn a_wired_council_handle_submits_the_review_case() {
        let registry = Arc::new(Mutex::new(phoenix_workforce::CouncilRegistry::new()));
        let handles = DelegationHandles::new().with_council(registry.clone());

        let execution = handles
            .execute(
                &DelegationDecision::CouncilReview {
                    reviewers: COUNCIL_REVIEWERS,
                },
                "t-council",
                "review the large diff",
                "context",
            )
            .await;
        match execution {
            DelegationExecution::Delegated { rung, run_id } => {
                assert_eq!(rung, "council");
                assert!(!run_id.is_empty());
            }
            other => panic!("expected a delegated council case, got {other:?}"),
        }
        let registry_guard = registry.lock().expect("registry");
        let cases = registry_guard.list();
        assert_eq!(cases.len(), 1, "one council case submitted");
        assert_eq!(cases[0].specialists.len(), COUNCIL_REVIEWERS);
        drop(registry_guard);
    }

    #[tokio::test]
    async fn a_wired_swarm_handle_proposes_the_worker_decomposition() {
        let handles = DelegationHandles::new().with_swarm(SwarmHandles {
            store: Arc::new(phoenix_swarm::MemorySwarmStore::new()),
            config: phoenix_swarm::SwarmConfig::default(),
        });

        let execution = handles
            .execute(
                &DelegationDecision::Swarm { workers: 3 },
                "t-swarm",
                "parallelize the migration",
                "context",
            )
            .await;
        match execution {
            DelegationExecution::Delegated { rung, run_id } => {
                assert_eq!(rung, "swarm");
                assert!(!run_id.is_empty(), "the persisted plan id is returned");
            }
            other => panic!("expected a delegated swarm plan, got {other:?}"),
        }
    }
}
