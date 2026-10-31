// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-swarm\src\lease\claim.rs
// original inline module name: scoped_reclaim_tests

    use super::*;
    use crate::storage::{MemorySwarmStore, SwarmStore};

    fn expired_lease(task_id: &str, swarm_id: &str) -> TaskLease {
        TaskLease {
            lease_id: format!("lease:{task_id}"),
            task_id: task_id.into(),
            swarm_id: swarm_id.into(),
            owner_id: "owner".into(),
            worker_id: Some("worker".into()),
            fence: FencingToken(3),
            generation: 3,
            state: LeaseState::Claimed,
            claimed_at: Some("2020-01-01T00:00:00Z".into()),
            expires_at: Some("2020-01-01T00:01:00Z".into()),
            partial_result: None,
            reclaim_reason: None,
            retries: 0,
        }
