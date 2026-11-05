//! Canonical `goals.core` service (`phoenix.goals.core`).
//!
//! One typed contract over Phoenix's durable goal state: work-goal lifecycle on the
//! `goal` table, thread continuation loops on the `goal_loop` tables. The service is a
//! facade over the central storage repositories — it owns no tables and runs no
//! SurrealQL — so every durable fact stays in `phoenix-storage-surrealdb` and every
//! operation stays owner-scoped.

pub mod api;
pub mod plugin;
pub mod service;

pub use plugin::GoalsPlugin;
pub use service::{GoalsService, RepositoryGoalsService, GOALS_SERVICE};

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::Arc;

    use phoenix_plugins::{PluginActivation, PluginHost};
    use phoenix_storage_surrealdb::records::goals::{
        GoalState as GoalLoopState, Judgement, Verdict,
    };
    use phoenix_storage_surrealdb::SurrealRepositories;

    async fn in_memory_service() -> Arc<RepositoryGoalsService> {
        let repositories = SurrealRepositories::open_in_memory("local")
            .await
            .unwrap();
        let repositories = repositories.scoped_to("local");
        RepositoryGoalsService::new(
            "local",
            repositories.tasks.clone(),
            repositories.goals.clone(),
            Some(repositories.goal_contracts.clone()),
            Some(repositories.ownership.clone()),
        )
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_plugin_registers_the_service_under_one_typed_name() {
        let service = in_memory_service().await;
        let mut host = PluginHost::new();
        let config = BTreeMap::from([(
            GoalsPlugin::ID.to_string(),
            PluginActivation {
                grants: BTreeSet::from([
                    "services.register".into(),
                    "routes.register".into(),
                ]),
                ..Default::default()
            },
        )]);
        host.mount(vec![Arc::new(GoalsPlugin::new(service))], &config)
            .await
            .unwrap();

        let status = &host.statuses()[0];
        assert_eq!(status.id, GoalsPlugin::ID);
        assert_eq!(status.state, phoenix_plugins::PluginState::Active);
        assert_eq!(host.route_contributions().len(), 1);
        // The host hands back the concrete provider; consumers use it through the
        // GoalsService trait it implements.
        let resolved: Arc<RepositoryGoalsService> = host.service(GOALS_SERVICE).unwrap();
        let goal = resolved
            .create_goal("inventory", None, None, None)
            .await
            .unwrap();
        assert_eq!(goal.state, phoenix_core::GoalState::Draft.as_str());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn work_goal_transitions_respect_the_state_machine_and_the_integrity_gate() {
        use phoenix_core::GoalState;

        let service = in_memory_service().await;
        let goal = service
            .create_goal("ship the release", Some("cut a tag".into()), None, None)
            .await
            .unwrap();
        assert_eq!(goal.state, GoalState::Draft.as_str());
        let id: phoenix_core::GoalId = goal.id.parse().unwrap();

        // A goal id that does not exist cannot transition.
        assert!(service
            .transition_goal(phoenix_core::GoalId::new(), GoalState::Active)
            .await
            .is_err());

        // Legal edge: Draft -> Planning lands durably.
        let planning = service
            .transition_goal(id, GoalState::Planning)
            .await
            .unwrap();
        assert_eq!(planning.state, GoalState::Planning.as_str());

        // Illegal edge: Planning -> Completed is rejected by the state machine before
        // any integrity question is even reached.
        let error = service
            .transition_goal(id, GoalState::Completed)
            .await
            .unwrap_err();
        assert!(
            error.to_string().to_lowercase().contains("illegal"),
            "unexpected error: {error}"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn goal_loops_exhaust_at_their_bounded_turn_budget() {
        let service = in_memory_service().await;
        let loop_id = service
            .create_loop(
                "thread-goals-core",
                "finish the audit",
                &["logs exist".into()],
                2,
            )
            .await
            .unwrap();

        let first = service
            .record_loop_turn(
                &loop_id,
                1,
                None,
                &Judgement {
                    verdict: Verdict::Continue,
                    reason: "still working".into(),
                    raw: "{}".into(),
                },
                false,
            )
            .await
            .unwrap();
        assert_eq!(first, GoalLoopState::Active);

        let second = service
            .record_loop_turn(
                &loop_id,
                2,
                None,
                &Judgement {
                    verdict: Verdict::Continue,
                    reason: "still working".into(),
                    raw: "{}".into(),
                },
                false,
            )
            .await
            .unwrap();
        assert_eq!(second, GoalLoopState::Exhausted);

        let turns = service.loop_turns(&loop_id).await.unwrap();
        assert_eq!(turns.len(), 2);
        let active = service.active_loop("thread-goals-core").await.unwrap();
        assert!(active.is_none(), "an exhausted loop is no longer active");
    }
}
