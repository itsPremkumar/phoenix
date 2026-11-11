//! Ownership enforcement for the HTTP API.
//!
//! Phoenix resources are owned by the account that created them. The guard resolves the
//! resource family and identifier from the request path, so ownership is enforced in one place
//! instead of being re-implemented in every handler.
//!
//! The rules are:
//!
//! - A resource owned by another account is `403 Forbidden`.
//! - A resource that does not exist is `404 Not Found`; the guard never reveals whether a
//!   foreign resource exists.
//! - A resource that has not been claimed yet (created before identity existed) is visible to
//!   the account that claims it, and to nobody else once it has been claimed.
//! - The service principal (the static machine token) is not a user, so it does not own
//!   resources. It may read them, because it is the local operator's own automation, but it
//!   can never take ownership of them.

use phoenix_security::identity::Principal;
use phoenix_storage_surrealdb::{OwnedResource, Ownership, OwnershipRepository};

/// The resource a request path refers to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnershipTarget {
    /// The resource family.
    pub resource: OwnedResource,
    /// The identifier within that family.
    pub id: String,
}

/// Path segments that name a collection or an operation, not a single resource.
///
/// `/api/bots/kill-switch` and `/api/swarms/evaluate` address the family, not one bot or
/// swarm, so they are never ownership-checked as a resource.
const RESERVED_SEGMENTS: &[&str] = &[
    "kill-switch",
    "departments",
    "events",
    "health",
    "overview",
    "organization-chart",
    "generate-org",
    "handoff",
    "quality-gate",
    "route-task",
    "select",
    "templates",
    "work-discovery",
    "working",
    "evaluate",
    "governor",
    "check",
];

/// Resolve the ownership target of a request path.
///
/// Returns `None` for paths that do not address a single owned resource.
pub fn ownership_target(path: &str) -> Option<OwnershipTarget> {
    let segments: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    match segments.as_slice() {
        // /api/threads/{id} and deeper sub-resources.
        //
        // The sub-resources carry the same ownership as the thread: a session's mode, its
        // name and its fork are the session's own, and a stranger may not widen the
        // permissions of somebody else's session.
        ["api", "threads", id, ..] => Some(OwnershipTarget {
            resource: OwnedResource::Threads,
            id: (*id).to_string(),
        }),
        // /api/goals/{goal_id}/tasks/{task_id}
        ["api", "goals", _goal, "tasks", task] => Some(OwnershipTarget {
            resource: OwnedResource::Tasks,
            id: (*task).to_string(),
        }),
        // /api/goals/{goal_id}
        ["api", "goals", id] => Some(OwnershipTarget {
            resource: OwnedResource::Goals,
            id: (*id).to_string(),
        }),
        // /api/bots/{bot_id}
        ["api", "bots", id] if !RESERVED_SEGMENTS.contains(id) => Some(OwnershipTarget {
            resource: OwnedResource::Bots,
            id: (*id).to_string(),
        }),
        // /api/swarms/{swarm_id}
        ["api", "swarms", id] if !RESERVED_SEGMENTS.contains(id) => Some(OwnershipTarget {
            resource: OwnedResource::Swarms,
            id: (*id).to_string(),
        }),
        // /api/memory/{memory_id}
        ["api", "memory", id] => Some(OwnershipTarget {
            resource: OwnedResource::Memories,
            id: (*id).to_string(),
        }),
        // /api/runs/{run_id} and its sub-resources (children, events, cancel).
        ["api", "runs", id, ..] => Some(OwnershipTarget {
            resource: OwnedResource::Runs,
            id: (*id).to_string(),
        }),
        // /api/approvals/{approval_id}/decision and /resume.
        ["api", "approvals", id, ..] => Some(OwnershipTarget {
            resource: OwnedResource::Approvals,
            id: (*id).to_string(),
        }),
        // /api/automations/{id} and its operations.
        ["api", "automations", id] if *id != "runs" => Some(OwnershipTarget {
            resource: OwnedResource::Automations,
            id: (*id).to_string(),
        }),
        ["api", "automations", id, _operation] if *id != "runs" => Some(OwnershipTarget {
            resource: OwnedResource::Automations,
            id: (*id).to_string(),
        }),
        _ => None,
    }
}

/// The outcome of an ownership check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnershipVerdict {
    /// The caller may proceed.
    Allowed,
    /// The resource belongs to another account.
    Forbidden,
    /// The resource does not exist.
    NotFound,
    /// Ownership storage could not establish authorization.
    Unavailable,
}

/// Check whether a principal may act on the resource addressed by a request path.
///
/// The guard only *denies* access; it never asserts existence. A resource that is not there is
/// left to the handler, which answers `404` for a well-formed identifier and `400` for a
/// malformed one. A resource owned by somebody else is refused here, before the handler runs.
pub async fn check(
    repository: &dyn OwnershipRepository,
    principal: &Principal,
    path: &str,
) -> OwnershipVerdict {
    let Some(target) = ownership_target(path) else {
        return OwnershipVerdict::Allowed;
    };
    // A principal that cannot own resources is the machine identity. It is the local
    // operator's own automation, so it may read and act, but it never owns anything.
    if !principal.can_own_resources() {
        return OwnershipVerdict::Allowed;
    }
    match repository
        .check_ownership(target.resource, &target.id, principal)
        .await
    {
        Ok(Ownership::Owned) => OwnershipVerdict::Allowed,
        Ok(Ownership::Foreign) => OwnershipVerdict::Forbidden,
        // Missing: the handler decides between `404` and `400`.
        Ok(Ownership::Missing) => OwnershipVerdict::NotFound,
        Err(_) => OwnershipVerdict::Unavailable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thread_paths_resolve_to_the_thread_family() {
        let target = ownership_target("/api/threads/thr_1").unwrap();
        assert_eq!(target.resource, OwnedResource::Threads);
        assert_eq!(target.id, "thr_1");
    }

    #[test]
    fn a_thread_sub_resource_carries_the_thread_ownership() {
        // A session's mode and its name are the session's own: a stranger may not widen
        // the permissions of somebody else's session.
        for path in [
            "/api/threads/thr_1/mode",
            "/api/threads/thr_1/name",
            "/api/threads/thr_1/fork",
        ] {
            let target = ownership_target(path).unwrap();
            assert_eq!(target.resource, OwnedResource::Threads, "{path}");
            assert_eq!(target.id, "thr_1", "{path}");
        }
    }

    #[test]
    fn task_paths_resolve_to_the_task_family() {
        let target = ownership_target("/api/goals/gol_1/tasks/tsk_1").unwrap();
        assert_eq!(target.resource, OwnedResource::Tasks);
        assert_eq!(target.id, "tsk_1");
    }

    #[test]
    fn goal_paths_resolve_to_the_goal_family() {
        let target = ownership_target("/api/goals/gol_1").unwrap();
        assert_eq!(target.resource, OwnedResource::Goals);
    }

    #[test]
    fn collection_paths_have_no_single_target() {
        assert!(ownership_target("/api/threads").is_none());
        assert!(ownership_target("/api/goals").is_none());
        assert!(ownership_target("/api/health").is_none());
    }

    #[test]
    fn operation_paths_are_not_treated_as_resource_ids() {
        assert!(ownership_target("/api/bots/kill-switch").is_none());
        assert!(ownership_target("/api/bots/departments").is_none());
        assert!(ownership_target("/api/bots/organization-chart").is_none());
        assert!(ownership_target("/api/swarms/evaluate").is_none());
        assert!(ownership_target("/api/swarms/governor/status").is_none());
        assert!(ownership_target("/api/automations/runs").is_none());
    }

    #[test]
    fn automation_paths_resolve_to_the_automation_family() {
        let target = ownership_target("/api/automations/auto_1").unwrap();
        assert_eq!(target.resource, OwnedResource::Automations);
        assert_eq!(target.id, "auto_1");

        // The operations on one automation are owned by the same resource.
        let target = ownership_target("/api/automations/auto_1/run").unwrap();
        assert_eq!(target.resource, OwnedResource::Automations);
        assert_eq!(target.id, "auto_1");
    }
}
