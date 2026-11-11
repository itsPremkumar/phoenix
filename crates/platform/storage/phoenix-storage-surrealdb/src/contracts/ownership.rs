//! Authenticated resource ownership and explicit installation ownership contract.

use async_trait::async_trait;
use phoenix_core::Result;
use phoenix_security::identity::UserId;

pub const LEGACY_OWNER: &str = "__legacy__";

/// The ownership scope the local operator works under when no account exists
/// (authentication disabled). The agent family's owner-scope mapping writes this
/// value on behalf of a principal that cannot own resources, and [`Ownership`]
/// checks must recognize the same equivalence on the read side: a resource
/// recorded under this scope belongs to the machine's local operator and to
/// nobody else, because only a local (non-user) principal ever maps to it.
pub const LOCAL_OWNER_SCOPE: &str = "local-user";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnedResource {
    Threads,
    Goals,
    Tasks,
    Bots,
    Swarms,
    Memories,
    Runs,
    Approvals,
    Automations,
    Projects,
}

impl OwnedResource {
    pub fn table(&self) -> &'static str {
        match self {
            OwnedResource::Threads => "threads",
            OwnedResource::Goals => "goals",
            OwnedResource::Tasks => "tasks",
            OwnedResource::Bots => "bots",
            OwnedResource::Swarms => "swarms",
            OwnedResource::Memories => "memory_items",
            OwnedResource::Runs => "runs",
            OwnedResource::Approvals => "approvals",
            OwnedResource::Automations => "automations",
            OwnedResource::Projects => "projects",
        }
    }
}

pub const OWNED_RESOURCES: &[OwnedResource] = &[
    OwnedResource::Threads,
    OwnedResource::Goals,
    OwnedResource::Tasks,
    OwnedResource::Bots,
    OwnedResource::Swarms,
    OwnedResource::Memories,
    OwnedResource::Runs,
    OwnedResource::Approvals,
    OwnedResource::Automations,
    OwnedResource::Projects,
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ownership {
    Owned,
    Foreign,
    Missing,
}

#[async_trait]
pub trait OwnershipRepository: Send + Sync {
    async fn resource_owner(&self, resource: OwnedResource, id: &str) -> Result<Option<String>>;
    async fn check_ownership(
        &self,
        resource: OwnedResource,
        id: &str,
        principal: &phoenix_security::identity::Principal,
    ) -> Result<Ownership>;
    async fn set_resource_owner(
        &self,
        resource: OwnedResource,
        id: &str,
        owner: &str,
    ) -> Result<bool>;
    async fn claim_legacy_rows(&self, owner: UserId) -> Result<Vec<(OwnedResource, usize)>>;
    async fn count_legacy_rows(&self) -> Result<usize>;
    async fn list_owned_ids(
        &self,
        resource: OwnedResource,
        owner: &str,
        limit: usize,
    ) -> Result<Vec<String>>;
}
