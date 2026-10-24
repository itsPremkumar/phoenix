//! Ownership scope for user-owned resources.
//!
//! Every user-owned table carries an `owner_id` holding a `users.id`. Rows that predate
//! identity are marked `__legacy__` and are claimed by the first owner account, so an existing
//! installation is never orphaned.
//!
//! Reads are *scoped* by owner: a principal only ever sees the resources it owns. The service
//! principal (the configured static token) is a machine identity, not a user, so it does not
//! own rows; it can still read them through an explicit, separately-audited path.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use phoenix_identity::UserId;
use rusqlite::params;

use crate::store::Store;
/// Marker used for rows that existed before ownership was introduced.
pub const LEGACY_OWNER: &str = "__legacy__";

/// The resource families that carry an owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnedResource {
    Threads,
    Goals,
    Tasks,
    Bots,
    Swarms,
    Memories,
    /// A run. It inherits the owner of the thread it belongs to.
    Runs,
    /// An approval. It inherits the owner of the run it was raised against.
    Approvals,
    /// A scheduled automation. It inherits the owner of the account that created it.
    Automations,
    /// A project. The tenant unit of collaborative work.
    Projects,
}

impl OwnedResource {
    /// The table name backing this resource family.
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

/// Every resource family that carries an owner.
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

/// The result of an ownership check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ownership {
    /// The requesting principal owns the resource.
    Owned,
    /// The resource exists but belongs to a different principal.
    Foreign,
    /// The resource does not exist.
    Missing,
}

/// Backend-neutral resource ownership operations used by API authorization.
#[async_trait]
pub trait OwnershipRepository: Send + Sync {
    async fn resource_owner(&self, resource: OwnedResource, id: &str) -> Result<Option<String>>;
    async fn check_ownership(
        &self,
        resource: OwnedResource,
        id: &str,
        principal: &phoenix_identity::Principal,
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

#[async_trait]
impl OwnershipRepository for Store {
    async fn resource_owner(&self, r: OwnedResource, id: &str) -> Result<Option<String>> {
        Store::resource_owner(self, r, id).await
    }
    async fn check_ownership(
        &self,
        r: OwnedResource,
        id: &str,
        p: &phoenix_identity::Principal,
    ) -> Result<Ownership> {
        Store::check_ownership(self, r, id, p).await
    }
    async fn set_resource_owner(&self, r: OwnedResource, id: &str, owner: &str) -> Result<bool> {
        Store::set_resource_owner(self, r, id, owner).await
    }
    async fn claim_legacy_rows(&self, owner: UserId) -> Result<Vec<(OwnedResource, usize)>> {
        Store::claim_legacy_rows(self, owner).await
    }
    async fn count_legacy_rows(&self) -> Result<usize> {
        Store::count_legacy_rows(self).await
    }
    async fn list_owned_ids(
        &self,
        r: OwnedResource,
        owner: &str,
        limit: usize,
    ) -> Result<Vec<String>> {
        Store::list_owned_ids(self, r, owner, limit).await
    }
}

impl Store {
    /// Read the owner of a resource row.
    pub async fn resource_owner(
        &self,
        resource: OwnedResource,
        id: &str,
    ) -> Result<Option<String>> {
        let pool = self.pool.clone();
        let table = resource.table();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let sql = format!("SELECT owner_id FROM {table} WHERE id = ?1");
                match conn.query_row(&sql, params![id], |row| row.get::<_, Option<String>>(0)) {
                    // A row with no owner has not been claimed yet, which is the same situation
                    // as a row explicitly marked as legacy.
                    Ok(Some(owner)) => Ok(Some(owner)),
                    Ok(None) => Ok(Some(LEGACY_OWNER.to_string())),
                    Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
                    Err(error) => Err(PhoenixError::Storage(error.to_string())),
                }
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Check whether a principal may act on a resource.
    ///
    /// A row owned by the requesting principal is `Owned`. A row owned by somebody else is
    /// `Foreign`. A row that does not exist is `Missing`. A row still marked as legacy is owned
    /// by whoever claimed the legacy rows, so it behaves like a normal owned row.
    pub async fn check_ownership(
        &self,
        resource: OwnedResource,
        id: &str,
        principal: &phoenix_identity::Principal,
    ) -> Result<Ownership> {
        match self.resource_owner(resource, id).await? {
            None => Ok(Ownership::Missing),
            Some(owner) => {
                if owner == LEGACY_OWNER {
                    return Ok(Ownership::Owned);
                }
                if principal.can_own_resources() && owner == principal.id.to_string() {
                    Ok(Ownership::Owned)
                } else {
                    Ok(Ownership::Foreign)
                }
            }
        }
    }

    /// Set the owner of a resource row.
    pub async fn set_resource_owner(
        &self,
        resource: OwnedResource,
        id: &str,
        owner: &str,
    ) -> Result<bool> {
        let pool = self.pool.clone();
        let table = resource.table();
        let id = id.to_string();
        let owner = owner.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let sql = format!("UPDATE {table} SET owner_id = ?2 WHERE id = ?1");
                let changed = conn
                    .execute(&sql, params![id, owner])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Claim every legacy (pre-identity) row for the given owner.
    ///
    /// Returns the number of rows claimed per resource family.
    pub async fn claim_legacy_rows(&self, owner: UserId) -> Result<Vec<(OwnedResource, usize)>> {
        let pool = self.pool.clone();
        let owner = owner.to_string();
        let resources = OWNED_RESOURCES;
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut claimed = Vec::with_capacity(resources.len());
                for resource in resources {
                    let sql = format!(
                        "UPDATE {table} SET owner_id = ?1 WHERE owner_id IS NULL OR owner_id = ?2",
                        table = resource.table()
                    );
                    let changed = conn
                        .execute(&sql, params![owner, LEGACY_OWNER])
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    claimed.push((*resource, changed));
                }
                Ok(claimed)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Count the rows still awaiting a legacy claim.
    pub async fn count_legacy_rows(&self) -> Result<usize> {
        let pool = self.pool.clone();
        let resources = OWNED_RESOURCES;
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut total = 0usize;
                for resource in resources {
                    let sql = format!(
                        "SELECT COUNT(*) FROM {table} WHERE owner_id IS NULL OR owner_id = ?1",
                        table = resource.table()
                    );
                    let count: i64 = conn
                        .query_row(&sql, params![LEGACY_OWNER], |row| row.get(0))
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    total += count as usize;
                }
                Ok(total)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List the ids of a resource family owned by the given owner.
    ///
    /// Unclaimed (legacy) rows are included, so an installation that has not been claimed yet
    /// still shows its existing resources to the operator who owns the installation.
    pub async fn list_owned_ids(
        &self,
        resource: OwnedResource,
        owner: &str,
        limit: usize,
    ) -> Result<Vec<String>> {
        let pool = self.pool.clone();
        let table = resource.table();
        let owner = owner.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let sql = format!(
                    "SELECT id FROM {table}
                     WHERE owner_id = ?1 OR owner_id IS NULL OR owner_id = ?2
                     ORDER BY created_at ASC LIMIT ?3"
                );
                let mut stmt = conn
                    .prepare(&sql)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![owner, LEGACY_OWNER, limit as i64], |row| {
                        row.get::<_, String>(0)
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }
}
