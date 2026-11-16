use std::sync::{Arc, Mutex};

use chrono::Utc;
use tracing::{info, warn};

pub const SELF_RUN_SCOPE_CHARS: usize = 20_000;
pub const SUBAGENT_SCOPE_CHARS: usize = 60_000;
pub const SWARM_SCOPE_CHARS_PER_WORKER: usize = 25_000;
pub const MIN_SWARM_WORKERS: usize = 2;
pub const MAX_SWARM_WORKERS: usize = 8;
pub const SUBAGENT_MAX_CHILDREN: usize = 4;
pub const COUNCIL_REVIEWERS: usize = 3;
pub const SELF_RUN_MAX_TURNS: u32 = 8;
pub const SELF_RUN_MIN_BUDGET_PERCENT: u64 = 25;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DelegationDecision {
    SelfRun,
    Subagent {
        max_children: usize,
    },
    Swarm {
        workers: usize,
    },
    CouncilReview {
        reviewers: usize,
    },
}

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

#[derive(Clone)]
pub struct SwarmHandles {
    pub store: Arc<dyn phoenix_swarm::SwarmStore>,
    pub config: phoenix_swarm::SwarmConfig,
}

#[derive(Clone, Default)]
pub struct DelegationHandles {
    subagents: Option<Arc<phoenix_subagents::SubagentRuntime>>,
    swarm: Option<Arc<SwarmHandles>>,
    council: Option<Arc<Mutex<phoenix_workforce::CouncilRegistry>>>,
}

impl DelegationHandles {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_subagents(mut self, runtime: Arc<phoenix_subagents::SubagentRuntime>) -> Self {
        self.subagents = Some(runtime);
        self
    }

    pub fn with_swarm(mut self, swarm: SwarmHandles) -> Self {
        self.swarm = Some(Arc::new(swarm));
        self
    }

    pub fn with_council(mut self, council: Arc<Mutex<phoenix_workforce::CouncilRegistry>>) -> Self {
        self.council = Some(council);
        self
    }

    pub fn subagents(&self) -> Option<&Arc<phoenix_subagents::SubagentRuntime>> {
        self.subagents.as_ref()
    }

    pub fn swarm(&self) -> Option<&Arc<SwarmHandles>> {
        self.swarm.as_ref()
    }

    pub fn council(&self) -> Option<&Arc<Mutex<phoenix_workforce::CouncilRegistry>>> {
        self.council.as_ref()
    }

    pub fn all_degraded(&self) -> bool {
        self.subagents.is_none() && self.swarm.is_none() && self.council.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DelegationExecution {
    SelfRun,
    Delegated {
        rung: &'static str,
        run_id: String,
    },
    AlreadyDelegated {
        run_id: String,
    },
    Degraded {
        rung: &'static str,
        reason: String,
    },
}

impl DelegationHandles {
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
