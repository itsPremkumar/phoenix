use phoenix_security::identity::Principal;
use phoenix_storage_surrealdb::{OwnedResource, Ownership, OwnershipRepository};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnershipTarget {
    pub resource: OwnedResource,
    pub id: String,
}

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

pub fn ownership_target(path: &str) -> Option<OwnershipTarget> {
    let segments: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    match segments.as_slice() {
        ["api", "threads", id, ..] => Some(OwnershipTarget {
            resource: OwnedResource::Threads,
            id: (*id).to_string(),
        }),
        ["api", "goals", _goal, "tasks", task] => Some(OwnershipTarget {
            resource: OwnedResource::Tasks,
            id: (*task).to_string(),
        }),
        ["api", "goals", id] => Some(OwnershipTarget {
            resource: OwnedResource::Goals,
            id: (*id).to_string(),
        }),
        ["api", "bots", id] if !RESERVED_SEGMENTS.contains(id) => Some(OwnershipTarget {
            resource: OwnedResource::Bots,
            id: (*id).to_string(),
        }),
        ["api", "swarms", id] if !RESERVED_SEGMENTS.contains(id) => Some(OwnershipTarget {
            resource: OwnedResource::Swarms,
            id: (*id).to_string(),
        }),
        ["api", "memory", id] => Some(OwnershipTarget {
            resource: OwnedResource::Memories,
            id: (*id).to_string(),
        }),
        ["api", "runs", id, ..] => Some(OwnershipTarget {
            resource: OwnedResource::Runs,
            id: (*id).to_string(),
        }),
        ["api", "approvals", id, ..] => Some(OwnershipTarget {
            resource: OwnedResource::Approvals,
            id: (*id).to_string(),
        }),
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnershipVerdict {
    Allowed,
    Forbidden,
    NotFound,
    Unavailable,
}

pub async fn check(
    repository: &dyn OwnershipRepository,
    principal: &Principal,
    path: &str,
) -> OwnershipVerdict {
    let Some(target) = ownership_target(path) else {
        return OwnershipVerdict::Allowed;
    };
    if !principal.can_own_resources() {
        return OwnershipVerdict::Allowed;
    }
    match repository
        .check_ownership(target.resource, &target.id, principal)
        .await
    {
        Ok(Ownership::Owned) => OwnershipVerdict::Allowed,
        Ok(Ownership::Foreign) => OwnershipVerdict::Forbidden,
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

        let target = ownership_target("/api/automations/auto_1/run").unwrap();
        assert_eq!(target.resource, OwnedResource::Automations);
        assert_eq!(target.id, "auto_1");
    }
}
