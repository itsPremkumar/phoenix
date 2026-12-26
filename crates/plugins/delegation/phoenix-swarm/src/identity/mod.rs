pub mod auth;
pub mod credentials;
pub mod sessions;

pub use auth::{authenticate_worker, parse_bearer, AuthenticatedWorker};
pub use credentials::IdentityService;

pub(crate) use crate::types::add_secs_rfc3339;

/// Database identity of the two swarm stores.
///
/// They are distinct on purpose: the storage layer keeps its tables in
/// `swarm`, while the swarm service store keeps its own in `swarms`. Naming
/// both here keeps the difference explicit instead of hiding it in two
/// unrelated `DB_NAME` constants.
#[cfg(feature = "surrealdb")]
pub(crate) const SWARM_STORAGE_DATABASE: &str = "swarm";
#[cfg(feature = "surrealdb")]
pub(crate) const SWARM_SERVICE_DATABASE: &str = "swarms";
