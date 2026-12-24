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

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Decode percent escapes the same way Axum's `Path` extractor does, so the id
/// checked by the guard is the id the handler will actually use. Invalid
/// escapes and non-UTF-8 byte sequences are left untouched.
fn percent_decode(segment: &str) -> String {
    let bytes = segment.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let (Some(high), Some(low)) =
                (hex_value(bytes[index + 1]), hex_value(bytes[index + 2]))
            {
                decoded.push(high << 4 | low);
                index += 3;
                continue;
            }
        }
        decoded.push(bytes[index]);
        index += 1;
    }
    String::from_utf8(decoded).unwrap_or_else(|_| segment.to_owned())
}

pub fn ownership_target(path: &str) -> Option<OwnershipTarget> {
    let decoded: Vec<String> = path
        .split('/')
        .filter(|part| !part.is_empty())
        .map(percent_decode)
        .collect();
    let segments: Vec<&str> = decoded.iter().map(String::as_str).collect();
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
    use std::future::Future;
    use std::pin::Pin;

    use phoenix_core::Result as CoreResult;
    use phoenix_security::identity::UserId;

    use super::*;

    /// Minimal stand-in for the repository: every resource is owned by a
    /// different account, so any consulted ownership check must deny.
    struct ForeignOwnershipRepository;

    // `OwnershipRepository` is an `#[async_trait]` trait; this crate does not
    // depend on the `async-trait` crate, so the methods are written in their
    // desugared (boxed future) form here.
    impl OwnershipRepository for ForeignOwnershipRepository {
        fn resource_owner<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _resource: OwnedResource,
            _id: &'life1 str,
        ) -> Pin<Box<dyn Future<Output = CoreResult<Option<String>>> + Send + 'async_trait>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(Some("usr_other".to_owned())) })
        }

        fn check_ownership<'life0, 'life1, 'life2, 'async_trait>(
            &'life0 self,
            _resource: OwnedResource,
            _id: &'life1 str,
            _principal: &'life2 Principal,
        ) -> Pin<Box<dyn Future<Output = CoreResult<Ownership>> + Send + 'async_trait>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            'life2: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(Ownership::Foreign) })
        }

        fn set_resource_owner<'life0, 'life1, 'life2, 'async_trait>(
            &'life0 self,
            _resource: OwnedResource,
            _id: &'life1 str,
            _owner: &'life2 str,
        ) -> Pin<Box<dyn Future<Output = CoreResult<bool>> + Send + 'async_trait>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            'life2: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(true) })
        }

        fn claim_legacy_rows<'life0, 'async_trait>(
            &'life0 self,
            _owner: UserId,
        ) -> Pin<
            Box<dyn Future<Output = CoreResult<Vec<(OwnedResource, usize)>>> + Send + 'async_trait>,
        >
        where
            'life0: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(Vec::new()) })
        }

        fn count_legacy_rows<'life0, 'async_trait>(
            &'life0 self,
        ) -> Pin<Box<dyn Future<Output = CoreResult<usize>> + Send + 'async_trait>>
        where
            'life0: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(0) })
        }

        fn list_owned_ids<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _resource: OwnedResource,
            _owner: &'life1 str,
            _limit: usize,
        ) -> Pin<Box<dyn Future<Output = CoreResult<Vec<String>>> + Send + 'async_trait>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(Vec::new()) })
        }
    }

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

    #[test]
    fn percent_encoded_ids_are_decoded_before_lookup() {
        let target = ownership_target("/api/automations/%61uto_victim").unwrap();
        assert_eq!(target.resource, OwnedResource::Automations);
        assert_eq!(target.id, "auto_victim");

        // Uppercase hex digits must decode too.
        let target = ownership_target("/api/automations/%41uto_upper").unwrap();
        assert_eq!(target.id, "Auto_upper");
    }

    #[test]
    fn invalid_percent_escapes_are_left_unchanged() {
        let target = ownership_target("/api/automations/%ZZuto_victim").unwrap();
        assert_eq!(target.id, "%ZZuto_victim");
        let target = ownership_target("/api/automations/%A").unwrap();
        assert_eq!(target.id, "%A");
    }

    #[test]
    fn ordinary_ids_are_unchanged() {
        let target = ownership_target("/api/automations/auto_plain").unwrap();
        assert_eq!(target.resource, OwnedResource::Automations);
        assert_eq!(target.id, "auto_plain");
    }

    #[test]
    fn encoded_reserved_segments_are_still_not_ids() {
        assert!(ownership_target("/api/bots/%6Bill-switch").is_none());
        assert!(ownership_target("/api/automations/%72uns").is_none());
    }

    #[tokio::test]
    async fn service_principal_is_subject_to_ownership_checks() {
        let repository = ForeignOwnershipRepository;
        let principal = Principal::service();
        assert!(!principal.can_own_resources());

        let verdict = check(&repository, &principal, "/api/automations/auto_victim").await;
        assert!(matches!(
            verdict,
            OwnershipVerdict::Forbidden | OwnershipVerdict::Unavailable
        ));
        assert_eq!(verdict, OwnershipVerdict::Forbidden);
    }
}
